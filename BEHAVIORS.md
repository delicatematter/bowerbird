# Behaviors

How Bowerbird behaves today, in plain words, to read and argue with. To disagree, give the statement's number, like "3.2", and what you want instead. Behavior can change. What never changes is in [`INVARIANTS.md`](INVARIANTS.md). The reasons behind these statements are in [`behavior-principles.md`](docs/behavior-principles.md).

A pull request that changes a behavior edits its statement here. Under each statement, **Tests** names the tests that fail when it breaks. **Waits on** names the open issue for what no test holds yet. `every_behavior_names_tests_that_exist` checks both. A Tests line never wraps, because the check reads only its first line. No number is ever changed or used again. When two statements merge, the lower number usually stays. A number that goes moves to [Retired numbers](#retired-numbers), which says where its rule went or why it was removed.

## 1. What you ask for

- **1.1** You ask for a film or a show and pick a profile. The profile says how good the files should be. A new request starts on your default profile (2.7). Asking again from the page of a removed film or show starts on the profile it had. A profile you pick while asking is for that film or show only.

  Before you ask, you see which media path the files would go to. You can pick another media path that could hold them. When files of that film or show are already in a media path, the rest go there too and there is nothing to pick.

  You can also add and remove its tags before you ask, as on its page (1.30). A tag typed when you press the add button is added too. The media path shown follows the tags, unless you picked one. The first search and the first download use those tags, so the download is saved for that media path (5.1).
  - Tests: `a_person_is_offered_the_choice_its_matches_then_the_rest`; `a_person_asks_from_the_web_ui_for_a_film_in_another_place`; `an_agent_asks_over_mcp_and_picks_when_the_name_is_unclear`; `ui/scripts/media-path-pick.test.ts`; `tags_given_on_asking_pick_the_media_path_and_its_download_folder` (`crates/bowerbird-engine/tests/download_folders.rs`); `each_user_starts_on_4k_and_only_make_default_moves_it`, `make_default_nudges_open_pages`, `new_want_profile_set_moves_only_the_callers_default`
  - Code: `metadata_lookup`; `AddDialog` (`ui/src/search.tsx`); `NewWantProfileSet`, `Nudge::NewWantProfile`, `useChoices`, `ProfileSelect`
- **1.2** Bowerbird first confirms which film or show you mean. It searches no tracker until it has. A film or show with no id from any metadata source is not confirmed, whatever else is stored for it. One you pick from the search results is confirmed at once.

  A request that carries ids is matched by its ids:
  - Bowerbird looks up the ids together. When that finds nothing, it looks up each id alone: TMDB, IMDb, and TheTVDB for a show. A film with only a TheTVDB id reads No match.
  - When no id finds anything, the try reads No match and names the ids. Bowerbird keeps trying on its usual schedule.
  - After three such tries in a row you get one warning. It names the film or show and the ids. Its action, Match by hand, opens the request. A match closes the warning.

  A request without ids is matched by its name and year. Until its first look-up ends, it reads Looking up. After that it reads what the last one came to, such as No match or No answer, and its page says when the next one is. It gets no such warning. Bowerbird takes the first of these that applies:
  - A result with exactly that name and year. When several have both, Bowerbird takes the one the metadata source lists first.
  - The only result of that year that fits in a looser way. It has the name as an alternative title, or its own name adds a year or a country.
  - The only result that fits and is one year off, when no result fits in the right year.

  A request may give no year. A film is then matched only when a single result fits. A show takes the result with exactly its name, unless another result has that name with a year or a country added.

  When several results fit and none of these decides, the request waits for you or an agent to pick. When nothing fits, Bowerbird tries again an hour later. Each miss doubles the wait, up to a day.

  When the metadata source gives no answer, the next try is 5 minutes later. Each such failure in a row adds 5 minutes, up to an hour. Once the source answers for any film or show, the others that got no answer are tried at once. Run now tries at once too, and a try that ends the same way leaves the wait as it was.

  Each look-up is a `title.lookup` Task (8.43), and Activity shows the one of a film or show you, an agent or a list asked for. After a miss the same Task waits for the next try. When you cancel it, the next look-up comes a day later, or at once when the film or show is asked for again. Many asked for at once start a second apart.

  These rules hold for a match and for a search you type:
  - When a name finds nothing, Bowerbird asks once more with the part before "with", a colon or a dash. A result with the whole name still counts as exact.
  - A blank name finds nothing and costs no call.
  - A year that is not 4 digits is left out of the search.
  - Tests: `a_film_with_only_a_tvdb_id_is_not_found_with_no_call` (`crates/bowerbird-metadata/tests/tmdb_answers.rs`); `an_agent_asks_over_mcp_and_picks_when_the_name_is_unclear`; `a_film_with_no_year_waits_for_a_match_and_takes_one`; `an_exact_name_and_year_wins_over_an_alias_or_a_suffix`; `the_source_choice_and_tmdb_apply_at_the_next_call`; `a_fresh_install_looks_a_film_and_a_show_up_through_the_project_relay_alone`, `an_install_that_set_its_sources_keeps_them`; `an_install_that_saved_a_gone_source_starts_on_the_relay` (`crates/bowerbird/src/fresh_metadata.rs`); `a_long_name_is_found_by_its_start_and_ranked_exact`, `a_long_show_name_is_matched_by_its_start_at_one_more_call`, `a_long_name_is_cut_before_its_first_join`; `a_blank_search_asks_nothing_and_a_year_not_of_4_digits_is_left_off`; `a_want_on_a_title_with_no_id_needs_a_match_and_is_never_searched`, `a_title_with_one_id_stays_matched` (`crates/bowerbird-engine/tests/no_match.rs`), `a_title_the_source_does_not_know_stays_as_it_is_with_the_reason` (`crates/bowerbird-engine/tests/adopted.rs`), `a_job_left_running_on_a_want_not_matched_ends_canceled` (`crates/bowerbird-engine/tests/no_match.rs`); `a_match_after_the_workers_to_the_same_entry_changes_nothing` (`crates/bowerbird-engine/tests/waking.rs`); `a_want_whose_ids_find_nothing_three_times_warns_once_until_one_of_them_matches` (`crates/bowerbird-engine/tests/no_match.rs`); `an_attempt_an_older_build_stored_reads`; `an_exact_tie_takes_the_sources_first_and_a_want_for_the_second_is_its_own_title`, `an_alternative_title_matches_when_one_result_of_the_year_has_it` (`crates/bowerbird-engine/tests/adopted.rs`); `a_canceled_look_up_comes_back_a_day_later`, `a_look_up_no_longer_needed_ends` (`crates/bowerbird-engine/tests/first_lookup.rs`); `a_pending_want_says_when_its_match_is_due` (`crates/bowerbird-engine/tests/flow.rs`)
  - Code: `Engine::queue_lookups`, `Engine::look_up_first` (`bowerbird-engine/src/first_lookup.rs`); `match_wanted` (`bowerbird-metadata/src/operations.rs`); `by_ids`, `each_alone` (`bowerbird-metadata/src/pick.rs`); `record_attempt` (`bowerbird-metadata/src/attempt.rs`); `Engine::match_want` (`bowerbird-engine/src/engine.rs`); `warning::no_match`, `warning::close_no_match` (`bowerbird-wants/src/warning.rs`); `useAnswers` (`ui/src/pages/Warnings.tsx`); `exactly`, `suffixed_namesake` (`bowerbird-metadata/src/pick.rs`)
- **1.3** You ask for a show by whole seasons. You cannot ask for a single episode, and an agent that names single episodes is refused. A season still airing is fetched episode by episode as each one comes out. A season you chose also gets the episodes added to it later. A request for the whole show gets later episodes only while New episodes is on (but see 6.8).

  New episodes is a separate choice: it says if seasons announced later are wanted too. Unless you choose otherwise, you get every episode now and later, except the specials. A request for no season and no new episodes is refused, and the add dialog reads Nothing.

  In the add dialog, Choose seasons starts with every season except the specials. Clear seasons turns every season off. On the show's page each season has a tick, and nothing happens until you save (1.40). Both list the newest season first, one row each, with how many episodes it has. The show's page also says how many of them you hold, and whether the season is searched for or downloads now.

  A tick means Bowerbird gets the season's missing episodes, and better files for those you have. A complete season can have it too.

  Each season on the show's page has Search, Choose and Delete, in that order. A button that cannot act stays in its place, and its tooltip says why. Search acts at once: it searches for that season alone, and makes it wanted if it is not. It waits while the season has a change you have not saved. Choose (1.14) and Delete (1.41) wait for your save, and Undo takes them back.

  Taking out a season does this:
  - Its files stay. Its episodes are no longer tracked, upgraded or downloaded.
  - If the season is still airing, New episodes turns off too. The page shows that before you save.
  - No other season changes.

  An episode you hold from a season you did not ask for still reads In Library. The season's count and the Library's counts include it. The request does not count it, judge it or search for it. This is also true after an import, and when a scan finds the file.

  A season announced later that New episodes took in has its tick too. New episodes can also take in episodes added later to a season you did not ask for. That season has no tick, and its line says how many of its episodes are wanted. A tick makes it wanted whole, and taking the tick out again takes those episodes out.

  A change to one season leaves every other season as it was, one wanted in part too. Deleting a season's files takes its tick out in the same save.

  A request stored by an older version may name single episodes. The first start changes it to whole seasons:
  - A season wanted in every episode stays wanted.
  - A season wanted in part is taken out, as above.
  - A request left with no season reads Canceled, and Ask again asks for those seasons whole (1.29).
  - Tests: `a_season_searched_alone_is_wanted_and_leaves_the_others` (`crates/bowerbird-engine/tests/title_update.rs`), `ui/scripts/want-actions.test.ts`; `all_takes_known_parts_and_future_decides_later_ones`; `specials_join_a_whole_show_only_when_asked_or_chosen`; `a_chosen_season_fetches_its_episode_announced_later`; `asking_for_another_season_reopens_a_done_want_and_a_canceled_one`; `single_episodes_read_from_a_stored_scope_and_are_refused_in_an_asked_one`, `a_season_is_whole_when_every_episode_has_it_or_is_yet_to_come`, `a_stored_want_of_single_episodes_rounds_down_to_whole_seasons_once`; `an_ask_for_nothing_or_of_a_removed_kind_is_refused`, `asking_again_keeps_a_shows_scope_unless_it_names_another` (`crates/bowerbird-engine/tests/asked_again.rs`); `ui/scripts/scope-adding.test.ts`, `ui/scripts/title-draft.test.ts`; `a_season_wanted_in_part_keeps_its_episodes_until_it_is_changed_itself` (`crates/bowerbird-engine/tests/title_update.rs`); `asking_one_season_of_a_held_show_takes_that_season_alone`, `an_import_asking_one_season_leaves_the_held_ones_in_the_library`, `a_scan_that_finds_a_season_not_asked_for_leaves_it_out_of_the_want` (`crates/bowerbird-engine/tests/held_asks.rs`); `a_season_that_joined_reads_wanted_stays_when_another_is_added_and_can_be_taken_out` (`crates/bowerbird-engine/tests/title_update.rs`); `a_new_episode_joins_the_one_want_and_without_one_is_skipped`; `a_show_becomes_a_part_per_episode_and_refresh_adds_new_ones`; `the_first_start_gives_a_followed_show_its_want_and_new_episodes_join_it`
  - Waits on #14: a local run, by hand
  - Code: `Selection`, `Scope::asked`, `Scope::covers_season`, `whole_seasons` (`bowerbird-core/src/want.rs`); `want::hold_part`, `want::change_seasons` (`bowerbird-wants/src/want.rs`); `round_down` (`bowerbird-wants/src/whole_seasons.rs`); `chosenStart` (`ui/src/scope-adding.ts`); `seasonSelected`, `seasonDeleted`, `seasonUndone` (`ui/src/title-draft.ts`), `seasonSearchOff` (`ui/src/want-actions.ts`), `Engine::search_within` (`bowerbird-engine/src/engine.rs`), `SeasonTable` (`ui/src/title-seasons.tsx`); `check_asks_something` (`bowerbird-wants/src/operations.rs`); `want::held_state` in `want::part_counts` and `title_read`; `gauges::set` (`bowerbird-wants/src/gauges.rs`), which repeats the rule in SQL; `judged` (`bowerbird-engine/src/operations.rs`); `ScopePicker` (`ui/src/scope.tsx`)
- **1.4** A film or show has one request for its whole life. Asking again uses that request, so nothing is downloaded twice. This holds for one already on disk and for one you canceled.

  Asking again does this:
  - It adds the seasons you name to those you asked for before. It never takes a season away.
  - It reopens a canceled request. It reopens a done request only when it adds something.
  - It changes the profile only when you name another profile.
  - It never turns off Locked (2.10).

  Asking for some seasons of a show you hold asks for those seasons only. Your files of other seasons join the request when you name their season, or when you give the show a profile on its page (2.11).

  Asking for more of a film or show that is already matched does not look it up again, so its poster, genre and tags stay. A show with no request yet is looked up again in two cases, because its stored episode list may be old:
  - You ask for a season its list lacks.
  - You ask for whole seasons without New episodes.

  A film or show on disk is recognized when the metadata source adds the year to its name, as in `Name (2018)`. One with the same name from another year stays separate.
  - Tests: `asking_one_season_of_a_held_show_takes_that_season_alone`, `an_ask_changes_the_profile_only_when_it_names_another_and_keeps_locked`, `picking_one_held_episode_asks_for_its_season_alone` (`crates/bowerbird-engine/tests/held_asks.rs`); `a_want_keeps_locked_on_the_title_it_moves_to`; `asking_again_changes_the_open_want`; `a_want_reuses_the_title_a_scan_adopted`; `a_want_and_a_scan_share_a_title_when_the_name_carries_its_year` (`crates/bowerbird-engine/tests/held_ids.rs`); `widening_takes_the_union`; `the_first_start_gives_each_title_one_want_or_none` (`crates/bowerbird/tests/kept_state.rs`); `the_first_start_moves_follow_onto_the_want_once`; `a_shows_one_want_lives_from_not_matched_to_done_and_back_on_one_id`; `a_films_one_want_lives_from_not_matched_to_done_and_back_on_one_id`; `asking_one_more_season_of_a_matched_show_keeps_its_match`, `asking_for_a_held_season_of_a_matched_show_is_done_at_once`, `asking_for_what_the_stored_list_lacks_matches_the_want`, `a_title_stored_with_no_genre_gains_one_at_its_refresh` (`crates/bowerbird-engine/tests/matched_asks.rs`); `asking_for_another_season_reopens_a_done_want_and_a_canceled_one`, `a_canceled_or_removed_film_asked_again_comes_back_on_its_want` (`crates/bowerbird-engine/tests/asked_again.rs`)
  - Code: `want::widen`, `Scope::widened`, `want::ask_in`, `want::set_scope`, `want::ask_pick`; `seasonToggled` (`ui/src/scope-adding.ts`); `judged` (`bowerbird-engine/src/operations.rs`); `first_start` (`bowerbird-wants/src/first_start.rs`) for an older store; `title::comparable_without_year`; `want::ask_in`, `scope_listed`, `want::add_in` (`bowerbird-wants/src/want.rs`)
- **1.5** There is no pause: you cancel a request instead. Canceling stops new downloads and keeps the files in your library. The request stays and reads Canceled until you ask for it again (1.29).

  You cancel on the film's or show's page, and it happens when you save (1.40):
  - For a film with no file, turn off Wanted.
  - For a show, untick every season and turn off New episodes.

  Before you save, the page names the downloads that will stop.

  A running download of a canceled request stops at once, an upgrade included. It is removed from the download client with its files (5.1), unfinished ones too. Until then, the pages show it as Stopping. While a finished download is moving into the library, the cancel is refused (5.15). A finished one that reads No place can be canceled, and then follows its tracker's seeding rule (5.8).

  Taking out one season stops that season's downloads in the same way, an upgrade of a file you hold included. A download that also holds an episode you still want goes on.

  Canceling one download without canceling the request is a different action (5.15).
  - Tests: `canceling_leaves_the_library_alone`; `a_cancel_stops_the_download_and_keeps_the_held_files`; `a_scope_narrowed_to_nothing_reads_canceled`; `a_start_spells_cancelled_as_canceled` (`crates/bowerbird/tests/kept_state.rs`); `a_canceled_wants_download_leaves_the_client_at_once`; `a_canceled_wants_download_reads_stopping_until_it_leaves_the_client`; `a_canceled_wants_running_upgrade_stops_and_its_held_file_stays`; `a_canceled_wants_upgrade_reads_stopping_until_asked_again`; `narrowing_past_a_held_episode_stops_its_running_upgrade_and_keeps_its_file` (`crates/bowerbird-engine/tests/better_copies.rs`)
  - Code: `want::cancel_in`, `Scope::nothing`; `wakes_worker`; `want::set_part_state` (`DownloadProgress::stopping`); `stop_reason` (`want::is_canceled`), `want::set_download`; `stop_reason` (`bowerbird-engine/src/engine.rs`)
- **1.6** A request stays after everything it asked for is in your library. It is then done. A better file still comes as 3.3 says. No page shows the word Done.

  A request is done when all of these are true:
  - Bowerbird has confirmed which film or show it is.
  - Every film or episode it asks for is in your library.
  - No later episode can still join it.
  - No file is off its size target (3.3). Apart from that, how good the files are does not matter.

  Two kinds of episode do not keep a request open. One is an episode the metadata source no longer lists. The other is an episode of an ended show with no air date, unless 6.1 counts it as out. A done show's request opens again when new episodes join it.

  A request that holds everything it asks for reads In Library, even while a file wants better (2.9). So does a show while later episodes may still join: on its Library card, on its own page and in search results. Only its card on Wants says why it is still there: Ongoing, or Not out yet when a later episode is already listed.

  Agents get one reason when a request has a file that wants better. When its files have different reasons, it shows the first of these:
  - Level: a file is below the profile's top level (`below_top_level`).
  - Size: a file is off its size target (`off_target`).

  A request with no such file has no reason. That is so when its files are at the top level near the target, or when it is Locked. The Library's Wants better filter lists exactly the films and shows that have a reason.
  - Tests: `a_fulfilled_want_stays_done_and_is_logged_once`; `a_show_is_done_once_it_ends_and_reopens_when_it_returns`; `an_ended_show_is_not_done_without_an_undated_episode_before_an_aired_one`; `a_dropped_part_lets_its_want_be_done_and_a_relisted_one_reopens_it`; `a_dropped_part_raises_no_still_wanted_and_settles_an_open_one`; `a_done_wants_old_events_and_jobs_go_and_an_open_ones_stay`; one core test per row of the done table, `a_film_held_is_done_at_once_whatever_its_quality` to `a_dropped_part_counts_only_with_a_file`; `a_shows_one_want_lives_from_not_matched_to_done_and_back_on_one_id`; `a_films_one_want_lives_from_not_matched_to_done_and_back_on_one_id`; `a_done_film_below_its_profile_wants_better_and_each_new_ask_searches_at_once` (`crates/bowerbird-engine/tests/held_below_profile.rs`), `the_wants_page_and_wants_better_agree_for_each_cause` (`crates/bowerbird-engine/tests/in_library_reason.rs`), `a_want_reads_the_first_reason_among_its_held_files`, "Off target lists under In Library, from either address" (`ui/scripts/wants-filter.test.ts`); `a_done_want_on_a_title_with_no_id_reads_open_and_is_tried_for_a_match`, `a_title_kept_apart_from_the_wanted_one_reads_refused_and_not_merged` (`crates/bowerbird-engine/tests/no_match.rs`); `an_ended_show_is_done_once_its_missing_episode_is_dropped_not_at_an_empty_answer` (`crates/bowerbird-engine/tests/flow.rs`); `a_canceled_or_removed_film_asked_again_comes_back_on_its_want` (`crates/bowerbird-engine/tests/asked_again.rs`)
  - Code: `want::fulfill`, `want::wanting_better_titles` (`bowerbird-wants/src/want.rs`); `WantProgress::done`, `Scope::closed`, `counts_toward_done`, `WantsBetterReason` (`bowerbird-core/src/want.rs`); `HeldJudgment::judged` (`bowerbird-engine/src/engine.rs`); `open_want!`, `done_want!`, `want::wants_waiting` (`bowerbird-wants/src/want.rs`)
- **1.7** Removing a film or show takes it out of the library. Neither a scan nor an import brings it back. A setting decides if its files are deleted too (8.5). Files that stay on disk no longer count in the library's number of files and size.

  After you remove it, the Library opens without it. Its page and its search result read Removed and offer Add film or Add show. That asks for it again and brings it back with any of its files still on disk. The add dialog counts those files under On disk. Matching another request to it also brings it back, and that request takes the place of its canceled one.
  - Tests: `a_removed_title_is_hidden_and_not_adopted`; `a_removed_title_stays_removed`; `an_import_leaves_a_removed_title_removed`; `a_removed_title_asked_again_adopts_its_kept_file_and_a_better_one_replaces_it`; `an_adopted_title_removed_takes_its_kept_file_back_by_an_add_and_by_a_match`; `a_match_takes_the_place_of_a_canceled_want_and_not_of_an_open_one` (`crates/bowerbird-engine/tests/kept_files.rs`); `a_strangers_file_at_the_kept_files_path_is_neither_adopted_nor_replaced`; `a_removed_films_kept_file_is_listed_taken_back_and_ignored` (`crates/bowerbird-engine/tests/kept_files.rs`); `a_removed_film_is_found_as_removed_and_asked_for_again`; `media_path_list_counts_what_each_media_path_holds`
  - Code: `want::bring_back`; `KEPT_FILES` (`bowerbird-wants/src/want.rs`); `AddDialog` (`ui/src/search.tsx`); `want::known_titles`, `want::by_ids` (`bowerbird-wants/src/want.rs`); `RemoveDialog` (`ui/src/title-dialogs.tsx`); `media_file::live_files_by_media_path`
- **1.8** The Library lists only films and shows with a file on disk. One you asked for with nothing on disk is listed only on Wants. It joins the Library when its first file arrives and leaves when its last file is gone.

  So a film is always exactly one of three things: in the library, asked for with no file yet, or neither.
  - Tests: `a_film_is_in_the_library_wanted_or_absent`; `titles_filter_page_and_count`
  - Code: `want::fulfill`; Held in `want::titles`; `want::IN_LIBRARY` in `want::titles`
- **1.9** Every page has one search box that finds films and shows as you type. It answers first from what Bowerbird already knows, then from the metadata source. A film or show you have or asked for opens its page. Any other opens the add dialog. Enter opens the highlighted row.

  Films and shows are ranked together, and the same search always gives the same order. The ranking goes by these, in turn:
  - How well the name fits. The whole name comes first, then a name that starts with your text, then one with a word that starts with it.
  - The year, when you typed one.
  - A film or show Bowerbird already has.
  - How well known it is: how many people rated it at the metadata source. A source without ratings counts 500 for each language it names the result in.

  When some results fit the name, those that do not are left out. A film or show you have stays in the first answer, however many other names the source gave before. When two results have the same name and year, each shows one more fact: a film its running time, a show its network. Every page shows the year once, even when the source's name already ends in it.

  When the metadata source fails, the search gives the reason and offers to add the name you typed as a film or as a show. That request is matched later (1.2).

  You can also search by an id, and then that film or show is the only result:
  - An IMDb id, `tmdb:` or `tvdb:` with a number, or an IMDb, TMDB or TheTVDB link all work.
  - `tmdb:` with a number means a film. An IMDb id is tried as a film first, then as a show.
  - One you have is found with no call to the metadata source. Any other is looked up by its id, never by its name. An unknown id finds nothing.
  - A TheTVDB link under `/series/` holds the show's short name, even when that is only digits. One under `/dereferrer/series/` or with `?tab=series&id=` holds its number.
  - Finding the number for a short name costs one call. TheTVDB can do it, directly or through the relay. TMDB cannot, so such a link then finds nothing.
  - Tests: `a_tvdb_link_reads_by_its_path_not_its_characters`; `a_tvdb_link_by_slug_finds_its_show_by_its_id_never_by_name`, `a_slug_no_show_has_finds_nothing_with_one_call`, `a_held_show_is_found_by_its_slug_with_one_call`, `a_tvdb_link_by_slug_reads_as_the_slug_of_a_show`; `a_tmdb_link_finds_its_film_with_one_lookup_direct_and_through_the_relay`, `a_tvdb_id_finds_its_show_with_no_search_by_name`, `a_title_bowerbird_has_is_found_by_any_of_its_ids_with_no_call`, `an_id_the_source_does_not_know_finds_nothing`, `an_imdb_id_is_looked_up_as_a_film_then_a_show`, `ids_and_links_read_as_ids`, `names_stay_names`; `a_person_asks_from_the_web_ui_for_a_film_in_another_place`; `a_name_and_year_shows_the_year_once`; `ui/scripts/page-frame.test.ts`; `ui/scripts/words.test.ts`; `one_name_and_year_reads_the_better_known_first_every_time`, `a_name_and_year_reads_the_better_known_first_every_time`; `films_and_shows_of_one_name_rank_by_votes_not_by_turns`, `two_shows_of_one_name_rank_the_better_known_first`, `a_two_word_query_lists_only_results_holding_it`; `a_show_without_votes_ranks_by_the_languages_it_is_named_in`, `a_show_is_found_by_its_english_name_with_its_ids`, `a_show_lists_every_aired_episode_with_its_tvdb_id`; `a_library_title_stays_in_the_answer_as_the_searched_cache_fills` (`crates/bowerbird-metadata/src/local.rs`)
  - Code: `MetadataSource::tvdb_id_by_slug`, `Tvdb::tvdb_id_of_slug`; `by_id::searched_id`, `SearchedId::kinds` (`bowerbird-metadata/src/by_id.rs`), `MetadataSearch::by_id` (`bowerbird-metadata/src/operations.rs`); `AddDialog`, `FoundFailed`, `SearchBar` (`ui/src/search.tsx`), `merge`, `apart`, `knownPath` (`ui/src/search-results.ts`), `metadata_search` without `kind`, `local`; `SearchOrder`, `votes`, `Ranked::order`, `rank_answer` (`bowerbird-metadata/src/local.rs`); `TitleFacts::votes`, `TitleFacts::name_languages`; `facts`, `Series::into_metadata` (`bowerbird-upstream/src/tvdb.rs`); `withoutYear`, `nameAndYear` (`ui/src/words.ts`)
- **1.11** You can narrow the Library, and the filters combine:
  - By name, media path, kind, tag, quality held, profile, and year or decade.
  - To complete or incomplete films and shows, or to those that want better files (1.6).
  - To Locked ones, or to those with a warning.

  A show is complete when you hold every episode that is out, wanted or not. The bar on its card is drawn from the same episodes.

  Each filter that is on shows above the list, and one click takes it off. With two or more on, Clear filters takes them all off. The media path is a tab instead. While a filter is on, the count reads like `0 of 17 Titles`.

  You can sort by name, year, size or when it was added. The Library starts at Recently added: the film or show whose newest file arrived last comes first. When a file arrived is decided like this:
  - For a file Bowerbird placed, it is when it was placed.
  - For a file a scan or an import found, it is the date Radarr or Sonarr gives for taking it in. Without one, it is the file's time on disk. It is never later than when Bowerbird found the file.
  - A file that replaces another, such as an upgrade, keeps the date of the file it replaced. A move changes no date.
  - A show takes the date of its episode that arrived last. A film or show with no file sorts after those with one, the one added to Bowerbird last first.

  The film's or show's own page and `title_list` give the same date. The first scan dates the files an older version recorded.

  The page's address keeps the filters and the sort, so a reload or a shared link shows the same list.

  You type the name, tag and year filters. They follow these rules:
  - A filter applies after a short pause in typing, or at once on Enter. Emptying the box takes the filter off.
  - Text the box cannot use also takes the filter off. The box is then marked and says what it takes.
  - The tag box takes only tags some film or show in the Library has, and offers them as you type. The year box takes only a year or a decade.
  - A name matches whatever its punctuation, spaces and capitals. For example, `pj hollow` finds P.J. Hollow. A name of punctuation alone filters nothing.

  The name filter on Wants works the same way.
  - Tests: `the_library_narrows_by_every_filter_together_and_sorts_four_ways`; `the_title_whose_newest_file_arrived_last_is_first` (`crates/bowerbird-engine/tests/recently_added.rs`), `an_upgrade_at_the_same_path_keeps_the_titles_place_in_recently_added` (`crates/bowerbird-library/src/media_file.rs`); `a_title_is_under_the_media_path_it_belongs_to`; `complete_is_every_part_out_held_wanted_or_not` (`crates/bowerbird-engine/tests/library_tabs.rs`); `ui/scripts/library-filter.test.ts`; `a_film_lists_what_the_organizer_sorts_and_filters_by_from_the_store_alone` (`crates/bowerbird-engine/tests/listed_title.rs`), `a_done_film_below_its_profile_wants_better_and_each_new_ask_searches_at_once` (`crates/bowerbird-engine/tests/held_below_profile.rs`); `reading_the_library_page_by_page_judges_each_title_once` (`crates/bowerbird-engine/src/operations.rs`); `a_name_filter_reads_past_punctuation_and_case` (`crates/bowerbird-engine/tests/library_tabs.rs`); `every_state_is_counted_whatever_the_filter_keeps`
  - Code: `title_list` (`crates/bowerbird-engine/src/operations.rs`), `TitleFilter`, `PartCounts::complete`, `want::warned`, `want::added_at` (`bowerbird-wants/src/want.rs`); `MediaFile::arrived`, `media_file::date_by_source` (`bowerbird-library/src/media_file.rs`); `filterOf`, `addressOf`, `chipsOf`, `libraryView` (`ui/src/library-filter.ts`); `Library`, `FilterBar` (`ui/src/pages/Library.tsx`); `Checkbox` (`ui/src/checkbox.tsx`); `FilterChips` (`ui/src/paged-list.tsx`); `TitleCard` (`ui/src/title-card.tsx`); `comparable` (`bowerbird-upstream/src/metadata_types/title.rs`), registered in SQL by `add_comparable` (`bowerbird-core/src/store/database.rs`); `name_has` (`bowerbird-wants/src/want.rs`); `TextFilter` (`ui/src/paged-list.tsx`); `countOfWhole` (`ui/src/words.ts`)
- **1.12** Each request shows one word for where it stands, such as Stalled, Downloading, Choosing or Missing. While a better file downloads, the word is the download's, and a done request stays done.

  Pages use the same word for a request, with these exceptions:
  - A film's or show's own page reads In Library while only better files download, with a note under it.
  - A show that waits for later episodes gives that reason only on Wants (1.6).
  - A search result does not say No Tracker. It reads In Library when you hold a file, and Wanted when you do not.

  Wants starts with the open requests, those that need you first. In Library and Canceled requests are left out until you ask for them. A request with a file off target is one of those under In Library (3.3).

  Above the list is a count of requests for each state, and each count is a filter. In Library and Canceled are counted even while the list leaves them out. A name filter does not change these counts.

  You can sort by state, name, date added, out date, last search or next search. The sort covers the whole list, not only the part loaded, and a reload keeps it.
  - Tests: `no_tracker_and_no_place_apply_only_with_something_to_search`; `a_done_wants_upgrade_shows_its_working_word_and_it_stays_done`; `a_shows_one_want_lives_from_not_matched_to_done_and_back_on_one_id`; `a_films_one_want_lives_from_not_matched_to_done_and_back_on_one_id`; `every_operation_serving_a_want_gives_it_the_same_word`; `title_list_wanted_hides_done_and_canceled_unless_named`; `title_list_wanted_leaves_out_an_off_target_want_unless_named` (`crates/bowerbird-engine/tests/better_copies.rs`); `with_its_only_tracker_removed_a_want_reads_no_tracker_until_nothing_is_to_search`; `a_downloads_want_and_parts_read_its_word_as_download_list_serves_it`; `ui/scripts/words.test.ts`; `ui/scripts/wants-filter.test.ts`; `wants_sort_by_name_added_and_release_before_paging`; `the_next_and_last_attempt_orders_put_those_without_one_last`; `every_state_is_counted_whatever_the_filter_keeps`
  - Code: `WantState::of`, `WantState::rank` (`bowerbird-core/src/want.rs`); `title_list_wanted`'s `states`; `STATES` (`ui/src/states.ts`), `wantLine` (`ui/src/words.ts`); `want::list`, `WantSort` (`bowerbird-wants/src/want.rs`); `SORTS`, `addressOf` (`ui/src/wants-filter.ts`); `want::list` (`bowerbird-wants/src/want.rs`); `StateCounts` (`ui/src/pages/Wants.tsx`)
- **1.13** Best means Bowerbird chooses the release. Choose means you do. Choose searches every tracker once for the film or season you ask about, and lists what they have.

  The trackers asked stand on one line, each with a spinner until it answers, then a check, or a cross when its search failed (3.23). The tip on a mark says how many releases it gave, or why it failed. When you open the list again, only the trackers that failed are asked again. The file you hold shows at once, and the releases once every tracker has answered or failed.

  Each release shows one score, and the highest score comes first. Against a file you hold, the score is the one that comparison gives. It leaves out the points that never count against a file (2.3). The list starts with ten releases, and the recommended one is always among them. Show all opens the rest.

  What you hold is always the first line, over the releases. It reads Your file, or Your files for a whole season, and cannot be chosen.

  A click on a release chooses it, and a second click unchooses it. Some rows carry a word:
  - Chosen: the release you clicked. A second word stays beside it, as in Chosen · Recommended.
  - Recommended: the release Bowerbird would take. Lock does not count here (2.10). It can be the one that is downloading, which reads Running too.
  - Same Release: the release your file came from.
  - A reason, in a word or two: the release is ruled out. A language reason names the audio, such as Hungarian audio. One that is only no better than your file gives no reason, unless it cannot be picked.
  - Running: a running download already holds that episode (1.24).
  - Not wanted: it holds only an episode your request leaves out. You can still pick it.
  - Left out: a season pack that also holds an episode your request leaves out. Bowerbird never recommends it. You can still pick it when that episode is in the season listed (4.8).

  When no release is recommended, one line over the list says why: Nothing recommended, then a reason, such as Score not high enough: 288 → 304, 388 needed. The reason shows what decided it for your file, then for the release, as in Activity. The number needed is the lowest score that would replace your file. When the releases have different reasons, it gives the reason of the one that came closest: the best release that is only no better than your file, else the best one ruled out. When no release listed is ruled out, it gives no reason.

  What a pick may overrule is in 4.8.

  For a whole season the list shows only season packs. It says No season pack when the trackers have only single episodes. On a show's page you can choose one episode instead. Picking a release of one episode asks for its whole season.

  With no release to list, it says Nothing found, No season pack or Unreleased, or Failed when every tracker failed. When Bowerbird cannot list releases at all, the reason stands in full in a red box.

  On a film's or show's page the list opens as a dialog. You pick a row and press Choose, and the pick waits for your save (1.40). From a warning, Choose takes the release at once. The tip beside Choose says which of the two it does, and that the Lock stays on when the film or show is Locked. After Choose another (5.15) it opens at the season or episode that was downloading. When it opens for a whole show, it starts at the first season with a wanted episode that is out and that you do not hold. Specials come last. A season with only one of its episodes wanted opens at that episode. A warning about one season opens at that season. A faded row cannot be chosen. A row that gives a reason and is not faded can. Two things cannot be chosen there:
  - A release that may not be picked, or that is already downloading.
  - Any release while the download client is down. The dialog gives the cause once.

  An agent's list also gives each release's size per hour, the unit a profile's levels use.
  - Tests: `each_search_says_what_it_asked_and_a_list_asks_for_what_it_is_for`, `a_pick_with_no_kept_list_searches_its_episode_and_is_then_listed_running` (`crates/bowerbird-engine/tests/pick_scope.rs`); `a_lower_release_picked_for_a_held_film_replaces_it_and_stays_until_asked`, `a_pick_on_a_locked_title_with_no_want_makes_one_an_agent_picks_on_again`, `a_list_scores_each_release_and_the_held_file`, `a_list_asked_with_progress_tells_each_trackers_answer_as_it_comes`, `a_list_asked_anew_asks_only_the_trackers_that_failed_again`, `a_list_of_a_locked_film_recommends_a_better_release`, `a_row_scores_as_its_comparison_with_an_adopted_file` (`crates/bowerbird-engine/tests/held_picks.rs`); `a_media_file_stored_without_not_found_decodes`; `a_one_episode_wants_season_list_judges_each_row_by_what_it_holds`, `a_running_episode_reads_running_on_its_season_list` (`crates/bowerbird-engine/tests/pick_one_episode.rs`); `ui/scripts/release-pick.test.ts`; `ui/scripts/tracker-answers.test.ts`; `a_pack_holding_a_left_out_episode_is_not_taken_and_stays_pickable`, `a_pack_holding_only_the_wants_parts_is_best` (`crates/bowerbird-engine/tests/pick_one_episode.rs`); `a_ruled_out_release_is_listed_picked_placed_and_kept_until_search_now`, `a_pick_of_no_release_one_not_listed_or_an_agents_of_another_film_is_refused_before_adding` (`crates/bowerbird-engine/tests/picks.rs`); `a_film_whose_rule_is_removed_is_not_searched_and_warned_once_until_the_rule_is_back` (`crates/bowerbird-engine/tests/no_media_path.rs`)
  - Code: `title_list_releases`, `ListedRelease::held`, `ListedRelease::pack`, `ListedRelease::score`, `TitleListReleasesOutput::held_file`, `ListedRelease::reason`, `Engine::ask_trackers`, `own_parts`, `holds_running` (`bowerbird-engine/src/pick.rs`); `MediaFile::release_name` (`bowerbird-library/src/media_file.rs`); `AddDialog` (`ui/src/search.tsx`), `TitlePick` (`ui/src/title-pick.tsx`); `ReleasePicker`, `headWords`, `useReleaseList` (`ui/src/release-picker.tsx`); `noneRecommended` (`ui/src/release-pick.ts`); `TrackerLine` (`ui/src/tracker-line.tsx`); `PickLists` (`bowerbird-engine/src/pick.rs`); `ReleaseName` (`ui/src/common.tsx`); `Subject::reskip_uncovered` (`bowerbird-engine/src/pick.rs`); `ListedRelease::per_hour` (`bowerbird-engine/src/pick.rs`); `ReleasePicker` (`ui/src/release-picker.tsx`); `TitlePick` (`ui/src/title-pick.tsx`); `openingSeason` (`ui/src/release-pick.ts`)
- **1.14** Choose works on one film or one season. A request never has to wait for you to pick.

  In the add dialog, Best is on when it opens. You can turn on Choose for a film or for exactly one season. It is off for a film that is not out, and for a season with nothing out yet. Bowerbird then chooses.

  Choose stays on when you change what you ask for. The add button works like this while it is on:
  - While the list loads, or shows releases and you have picked none, the add button is off.
  - While you ask for no season or for more than one, the add button is off and says why, such as Too many.
  - When the list has nothing you could pick, the add button works, and Bowerbird chooses.

  On its page, a film offers Choose, and so does every season of a show, wanted or not. Files you hold do not matter. A release chosen for a season you do not want makes that season wanted, and no other. It also reopens a canceled request.

  Choose is off, and its tooltip says why, in these cases:
  - Nothing of the film or season is out yet.
  - Nothing can be searched for now, as with No Tracker.
  - The film's request is canceled.
  - A better file for the film is already downloading. Cancel that download first.
  - A download of the film, or of the whole season, is moving into the library (5.15).

  An agent that names a release follows the same rule. With nothing to pick, the request is added, Bowerbird chooses, and the answer says the named release was not taken. The agent is refused in three cases:
  - No tracker lists the name, but other releases can be picked.
  - The release is listed but cannot be picked (4.8).
  - The name is for a season, an episode or an absolute episode number the show does not have.
  - Tests: `a_pick_for_a_season_not_wanted_wants_that_season_alone` (`crates/bowerbird-engine/tests/title_update.rs`), `ui/scripts/want-actions.test.ts`; `with_nothing_to_pick_a_named_release_is_added_on_best_release`; `a_film_not_out_lists_nothing_and_is_added_on_best_release`; `what_a_show_lacks_lists_nothing_and_is_refused_by_name_with_no_search`; `a_name_for_an_episode_not_out_yet_is_added_on_best_release` (`crates/bowerbird-engine/tests/picks.rs`); `ui/scripts/release-pick.test.ts`
  - Code: `any_out`, `any_pickable`, `named`, `Engine::listed` (`bowerbird-engine/src/pick.rs`); `pickAtOf`, `addedWith`, `canAdd` (`ui/src/release-pick.ts`); `pickOff`, `seasonPickOff` (`ui/src/want-actions.ts`)
- **1.15** A long list loads more by itself as you scroll near its end. The Library, Wants, Downloads, Import, Activity, Warnings and Compare work this way, with no Next or Show more button. A list with another list below it scrolls in its own box, so you can still reach the one below. Going back from a film's or show's page to the Library shows the same place in the list.
  - Waits on #14: a local run, by hand
  - Code: `usePagedList`, `MoreOnScroll`, `ScrollBox` (`ui/src/paged-list.tsx`); the Back scroll in `useLocation` (`ui/src/router.tsx`)
- **1.16** A film or show keeps its main genre and its rating from the metadata source's last answer. The genre is the first one the source lists. The rating is the source's score out of 10. TMDB gives films a score, and TheTVDB gives none. When there is no rating, or nobody voted, none is shown. The genre, rating and tags are renewed each time the film or show is looked up again (6.15).

  A card in the Library shows the genre, the rating and the year. A mark and a tint tell a film from a show, never a word. The card gives a state only when there is something to know, so one you simply hold shows none. It gives the size of what you hold, but never a number of episodes or files. When a scan could not find some of its files, it reads File not found for one and Files not found for more.

  An agent can list only the films and shows rated at least a given score. Those with no rating are then left out.
  - Tests: `a_film_has_its_genre_and_a_rating_once_voted_on`; `a_rating_is_stored_and_served_as_its_score`; `a_title_is_looked_up_again_by_age_and_takes_what_the_source_says` (`crates/bowerbird-engine/tests/metadata_refresh.rs`), `a_lowest_rating_lists_only_titles_at_or_above_it` (`crates/bowerbird-engine/tests/library_tabs.rs`); `an_adopted_film_with_one_fit_gets_what_the_source_says_and_serves_it` (`crates/bowerbird-engine/tests/adopted.rs`)
  - Code: `fill_in`, `TitleFilter::min_rating` (`bowerbird-wants/src/want.rs`); `Rating`, `TitleFacts::genre` (`bowerbird-upstream/src/metadata_types/metadata.rs`); `TitleCard`, `KindMark` (`ui/src/title-card.tsx`)
- **1.18** Each request on Wants is a card for its film or show, drawn as in the Library, and it opens the same page. The card always gives the request's state, In Library included. While it downloads, the state has the percent. The Profile, what the last search came to and the download's other facts are on the page of the film or show.

  The card also shows:
  - When Bowerbird last searched. The time is when the trackers were asked, not when the search ended. The film's or show's page gives the same time.
  - When the next search is due, if one is. For a request that is not matched yet, both times are about matching instead.

  With nothing on disk, agents get the best release the last search saw and did not take. It has the quality, the trackers that offered it and why it was not taken. A show has this for each season with no episode on disk.

  A download's facts come in the same order on Downloads and in Activity: percent, speed, time left, upload speed, seeders, leechers, size. A film's own page leaves out the upload speed and the leechers. A show's own page sums up its downloads in one line. A download waiting in the download client's queue reads Queued. If it already fetched some, as in a recheck, its bar still shows that part.
  - Tests: `the_last_attempt_reads_the_newest_job_not_canceled_or_the_match_try`; `a_jobs_outcome_is_one_word`; `a_missing_film_serves_its_next_search_and_the_best_release_the_last_one_saw` (`crates/bowerbird-engine/tests/want_cards.rs`); `ui/scripts/words.test.ts`; `a_show_serves_the_best_release_seen_only_for_seasons_with_nothing_held` (`crates/bowerbird-engine/tests/want_cards.rs`); `title_list_wanted_serves_each_wants_title_as_title_list_counts_it` (`crates/bowerbird-engine/tests/want_cards.rs`)
  - Waits on #14: a local run, by hand
  - Code: `want::with_last_attempt`, `want::want_summaries` (`bowerbird-wants/src/want.rs`); `Engine::search_starts` (`bowerbird-engine/src/engine.rs`); `Wants` (`ui/src/pages/Wants.tsx`); `TitleCard` (`ui/src/title-card.tsx`); `want::with_best_seen` (`bowerbird-wants/src/want.rs`); `want::want_summaries` (`bowerbird-wants/src/want.rs`); `DownloadBar` (`ui/src/common.tsx`); `wantCardState`, `wantLine`, `downloadWords`, `downloadLine` (`ui/src/words.ts`)
- **1.24** A release you pick can replace a running download, also one still Queued. When one download holds everything you ask about, or several episodes of the season you ask about, Choose still lists the releases. The page of a film you already hold is the exception: its Choose is off while a better file downloads (1.14), and Choose another opens the list (5.15). The running download's release reads Running and cannot be picked. When you pick another, the dialog names the download it replaces before you press Choose, and says when stopping it is likely a hit and run (5.47).

  Bowerbird then removes the running download with its files and blocks its release (4.8). The one you picked downloads instead. If you pick one episode out of a season pack that is downloading, only that episode is taken from the pack. The pack goes on for the others.

  Picking the release your file already came from changes nothing. The job ends as done, and its step says the file was already in place. The download keeps the time its seeding began. The step says the file was placed before a restart only when Bowerbird restarted in the middle of placing it.
  - Tests: `a_pick_replaces_the_running_download` (`crates/bowerbird-engine/tests/picks.rs`); `a_pick_not_in_the_client_yet_can_be_canceled_or_replaced`, `a_cancel_asked_while_the_client_takes_the_release_removes_its_download` (`crates/bowerbird-engine/tests/held_picks.rs`); `a_season_pick_replaces_the_pack_that_fills_a_part_of_it` (`crates/bowerbird-engine/tests/season_packs.rs`); `a_pick_with_no_kept_list_searches_its_episode_and_is_then_listed_running` (`crates/bowerbird-engine/tests/pick_scope.rs`); `taking_the_release_a_held_file_came_from_again_places_nothing` (`crates/bowerbird-engine/tests/held_picks.rs`); `a_restart_while_unpacking_verifying_or_placing_places_the_episode_once` (`crates/bowerbird-engine/tests/restarts.rs`)
  - Code: `Subject::free_for_pick` (`bowerbird-engine/src/pick.rs`); `job::ask_pick_over`, `job::give_to_pick` (`bowerbird-engine/src/job.rs`); `Engine::picked_over` (`bowerbird-engine/src/engine.rs`); `in_flight::named_by` (`bowerbird-library/src/in_flight.rs`); `ReleasePicker` (`ui/src/release-picker.tsx`)
- **1.29** A canceled request reads Canceled on Wants. When you hold files of that film or show, its card in the Library, its page and its search result read what you hold instead. With nothing on disk, it reads Canceled everywhere. It still shows when it was last searched.

  In search results, a canceled request with nothing on disk offers only Ask again. Ask again asks for the seasons it had before the cancel, then opens the page. A request that never had seasons asks for the whole film or show.

  Searching for a canceled request starts nothing and says Canceled. Picking a release by name reopens it (4.8).
  - Tests: `asking_one_season_of_a_held_show_takes_that_season_alone` (`crates/bowerbird-engine/tests/held_asks.rs`); `a_canceled_want_holding_nothing_lists_canceled` (`crates/bowerbird-wants/src/want.rs`); `a_season_asked_for_is_searched_at_once_and_the_rest_waits` (`crates/bowerbird-engine/tests/asked_again.rs`); `a_canceled_wants_search_result_offers_its_ask_again`; `a_pick_reopens_a_canceled_film_and_takes_it`
  - Code: `WantState::of_title` (`bowerbird-core/src/want.rs`), read by `summaries` (`bowerbird-wants/src/want.rs`) and `with_states` (`bowerbird-metadata/src/operations.rs`); `TitleSide` (`ui/src/title-side.tsx`); `TitleSearch` (`bowerbird-engine/src/operations.rs`); `with_searched_at`, `wants_of_titles` (`bowerbird-wants/src/want.rs`); `ResultRow` (`ui/src/search.tsx`); `searchedNothing` (`ui/src/title-head.tsx`)
- **1.30** You can add a tag to a film or show on its page, or remove one. It is kept once you save (1.40). The box offers the tags other films and shows have.

  A tag is saved in lowercase, with its words joined by `-`. The page shows that form as you type, so `Favorite Films!!` reads `favorite-films`. A tag you add has at most 40 characters. The page refuses a longer one as you type, and an agent's call is refused too.

  Tags that automations gave come first, then those people added. Each group is in alphabetical order. Adding a tag leaves the others in place. Saving tags alone starts no search.
  - Tests: `a_tag_over_forty_characters_is_refused`; `a_tag_added_holds_at_most_forty_characters`; `tags_are_plain_lowercase_words`; `ui/scripts/placement-rules.test.ts`; `a_tag_taken_off_in_add_judges_no_release` (`crates/bowerbird-engine/tests/picks.rs`); `a_want_that_joins_a_held_title_brings_its_tags` (`crates/bowerbird-wants/src/want.rs`)
  - Code: `Tag::MAX_CHARS`, `Tag::check_added` (`bowerbird-core/src/tag.rs`), called by `title_update` and `title_create`; `tagOf`, `tagTooLong` (`ui/src/placement-rules.ts`), held to Rust's by `tag_forms.json`; `TagEditor` (`ui/src/title-head.tsx`)
- **1.35** A film or show has one page, whether you asked for it or hold it. The Library and Wants both lead there, and an old link to a request opens it.

  The left side only shows things: the poster, the state and the facts of the files on disk. With no file, a film shows its release dates while one is still to come.

  The right side has one line for each thing you can set:
  - Profile, Download, Media path, Tags, Match and Locked. Download says what is wanted, or what downloads now. A show with no season wanted reads Nothing wanted.
  - Wanted, for a film with no file. Turning it off cancels the request (1.5).
  - New episodes, for a show that has not ended.

  Media path shows where the files are: the whole path of a film's file, or a show's folder. With no file it shows where the next one goes. You can always change it (8.33). A show also has its list of seasons (1.3). There, each held episode shows its quality, such as `720p TV`, and reads In Library until a better file downloads.

  Changes wait on the page, marked as changed, until you press Save (1.40). On a phone, the bar with these buttons stays at the bottom of the screen. Search, Cancel on a download, Remove, Forget and search on a refused release, and Want it again beside an incomplete file act at once.

  Search and a film's Choose stay in their place, and are off with the reason in their tooltip when they cannot act. On a show, Search asks for every wanted season. When a search starts nothing, it says why. It says Already running only when nothing else stopped the search.

  The size bar compares the files with the target of the level they meet. While a better file is wanted, it uses the profile's first level. While a film downloads, the page names the release.

  Last search says why nothing was taken. Refused releases are listed below, each with Forget and search (7.11). A done request offers neither this nor Forget and search again.
  - Tests: `ask_again_offers_the_scope_a_canceled_want_had` (`crates/bowerbird-engine/tests/asked_again.rs`); `ui/scripts/title-draft.test.ts`, `ui/scripts/want-actions.test.ts`, `ui/scripts/words.test.ts`
  - Code: `offers`, `searchOff` (`ui/src/want-actions.ts`), `wantedWords` (`ui/src/words.ts`), `sizesFor` (`ui/src/size-slider.tsx`); `WantRecord::keep_canceled`, `with_ask_again` (`bowerbird-wants/src/want.rs`); `AskAgain` (`ui/src/ask-again.tsx`); `TitleLines` (`ui/src/title-lines.tsx`); `CancelDownload` (`ui/src/cancel-download.tsx`); `TitlePage`, `Drafted` (`ui/src/pages/TitlePage.tsx`); `TitleSide` (`ui/src/title-side.tsx`); `saveInput` (`ui/src/title-draft.ts`); `WantAddress` (`ui/src/App.tsx`)
- **1.37** You cannot ask for anything while the Library has no media path. Every way of asking is refused: the search, a film's or show's page, an agent and an import. The refusal says to add a media path in Settings > Storage. The add dialog reads No Media path, links to Settings > Storage, and its add button stays off.
  - Tests: `title_create_is_refused_while_no_media_path_takes_the_title` (`crates/bowerbird-engine/tests/no_media_path.rs`); `an_import_is_refused_while_no_media_path_exists` (`crates/bowerbird-compare/tests/no_media_path.rs`)
  - Code: `no_media_path_at_all`, `unplaceable_of` (`bowerbird-library/src/media_path_storage.rs`); `Shared::refuse_with_no_media_path` (`bowerbird-compare/src/import/operations.rs`); `AddDialog` (`ui/src/search.tsx`)
- **1.40** You can change several things of a film or show and save them together (`title_update`). They are its match, tags, profile, Locked, wanted seasons, new episodes, media path, picked releases and seasons to delete (1.41). Nothing happens until you save.

  Save makes the changes at once. Only a save that deletes files of a season asks first. It names the seasons, their folders, and how many files and how much space go, and its button reads Save and delete.

  An agent can ask for a plan first. The plan asks no tracker and changes nothing. It says:
  - what is searched for once saved. A new profile, a new match, Locked turned off, or a film or season turned on searches by itself, and cannot be saved without it (2.8, 2.10).
  - what moves, from where to where
  - what is deleted
  - which downloads stop
  - which running downloads a new profile rules out (2.13), and that each is removed with its files once another release that fits is found
  - the film or show as it would be saved, with the tags a new match brings

  Beside a change, the page says what the save will look for, such as Larger files wanted for 3 episodes once saved, or Searches 8 missing episodes on a season. A line under the settings, Once saved, names what a new match searches for, the running downloads the save stops, with a likely hit and run (5.47), and those a new profile rules out (2.13). Save stays off until the page has worked this out for the newest change. The page and the plan say only what the request will look for once saved. A held season you do not want is not counted. Smaller or larger is said only of files at the profile's top level. Any other file is looked for as better, and so is one that already meets the profile when the save searches for it (3.3). When nothing can be searched, they say why instead, such as No Tracker.

  One refused change refuses the whole save. The page says why under each refused change as soon as you make it, and Save stays off until you change or undo it. A fault that may pass, such as a metadata source that does not answer, is said only once you save. A picked release cannot be saved together with a new match, because it was listed for the old one.

  Nothing can be wanted without a profile. The page marks Profile as Required, and Save stays off until you pick one.

  The save makes the match first and searches once, at the end. A save that asks for nothing more searches for nothing.
  - Tests: `a_plan_says_what_a_save_does_and_changes_nothing`, `a_save_makes_every_change_and_searches_once`, `a_refused_save_changes_nothing`, `taking_out_a_season_still_airing_stops_new_episodes_and_a_finished_one_does_not`, `a_match_goes_first_so_the_seasons_are_the_new_entrys`, `a_download_is_canceled_with_its_season_until_it_moves_into_the_library`, `a_save_takes_a_release_for_each_of_two_seasons`, `a_plan_looks_for_better_only_over_what_stays_wanted`, `a_file_seeks_a_size_only_at_the_top_level`, `a_plan_says_when_nothing_can_be_searched` (`crates/bowerbird-engine/tests/title_update.rs`); `ui/scripts/title-draft.test.ts`, `ui/scripts/words.test.ts`
  - Code: `TitleUpdate`, `Engine::save_title`, `looks` (`bowerbird-engine/src/title_update.rs`); `HeldJudgment::seeks` (`bowerbird-engine/src/engine.rs`); `soughtWords`, `releaseWords` (`ui/src/words.ts`); `usePlanned`, `saveTitle` (`ui/src/title-save.ts`); `DeleteSeasonsDialog` (`ui/src/title-dialogs.tsx`); `Scope::with_seasons` (`bowerbird-core/src/want.rs`)
- **1.41** You can delete the files of a season. On the page of a show, Delete also takes out the season's tick. An agent names each season, and it happens in the same save as your other changes (1.40). The setting that deletes the files of removed films and shows (8.5) does not matter here, because the season was named.

  A file that also holds an episode of another season stays. The delete is refused in these cases:
  - The season is still wanted once saved.
  - A media path that holds one of the files is not loaded (8.4).
  - Bowerbird is in Shadow and the season has files.
  - Tests: `deleting_a_season_deletes_its_files_only_and_keeps_a_file_another_season_shares`, `a_refused_save_changes_nothing`, `a_season_deleted_after_a_cancel_leaves_no_part_available_or_missing`, `in_shadow_a_save_refuses_a_move_and_a_deletion` (`crates/bowerbird-engine/tests/title_update.rs`)
  - Code: `delete_seasons` (`bowerbird-engine/src/title_update.rs`); `clear_files` (`bowerbird-engine/src/engine.rs`)
- **1.42** When the tags of a film or show on disk send it to another media path (5.31), Bowerbird suggests a move there to an agent: the answer to a save that changes a tag says so, and so does its plan. The page of the film or show does not show it. Nothing moves by itself.

  A media path that would take it only because it is the last for its kind is never suggested. Nothing is suggested for a film or show whose media path you picked yourself.
  - Tests: `a_tag_whose_rule_matches_another_media_path_suggests_a_move_and_moves_nothing` (`crates/bowerbird-engine/tests/title_update.rs`)
  - Code: `media_path_choice::suggested` (`bowerbird-library/src/media_path_choice.rs`)
- **1.43** You can follow a list kept elsewhere, and each film and show on it becomes wanted. You add lists in Settings > Connections, under Lists. A list is one of three kinds:
  - Plex Watchlist: the watchlist of the account whose token you give.
  - Trakt: a user's watchlist or one of their public lists, read with the Client ID of your own Trakt app.
  - Custom address: a JSON list at an address, such as one on MDBList. An IMDb or a Letterboxd list goes on MDBList first, and you add its address there.

  Each list has a profile and tags, which each new film and show from it gets. A list takes both films and shows. A show is asked for whole, with its new episodes and without its specials.

  You add a list through its Preview, which reads the list and saves nothing. A list turned on, or changed to read another place, goes through it too. It counts what the list will ask for, and what it will not, by reason: in the library or on Wants, removed or canceled here, kept off lists in Radarr or Sonarr (8.7), or without an id.

  Connect reads each list and shows how many films and shows it holds, or why it did not answer. A token and a Client ID are secrets (9.7). A list cannot be saved on without the one it needs.
  - Tests: `a_saved_list_asks_for_what_is_new_on_it_and_leaves_the_rest_alone`, `a_preview_counts_and_saves_nothing`, `plex_and_trakt_are_read_whole_and_one_that_fails_stops_no_other`, `a_lists_profile_is_renamed_with_it_and_not_removed` (`crates/bowerbird/src/followed_lists.rs`), `an_address_reads_the_mdblist_form` (`crates/bowerbird-lists/src/read.rs`), `each_kind_takes_its_own_fields_and_needs_its_key_while_on` (`crates/bowerbird-lists/src/list.rs`); `ui/scripts/lists.test.ts`
  - Code: `Lists::follow` (`bowerbird-lists/src/follow.rs`), `Readers` (`bowerbird-lists/src/read.rs`); `ListRows` (`ui/src/pages/SettingsBlocks.tsx`), `ListPreviewDialog` (`ui/src/list-preview.tsx`)
- **1.44** A list only adds, once an hour (3.7) and when you save it.
  - A film or show already here keeps its profile, its wanted seasons and Locked.
  - One you removed or canceled is not asked for again while it is on the list. You can still ask for it.
  - One taken off the list stays as it is here. So does everything from a list you turn off or delete.
  - A condition on a list (5.50) also holds for what was taken off the list. It never holds for what came from another list of the same name. When a list is changed to read another place or another Plex account, or its name is given to another list after a delete, the films and shows of the old list no longer count as on it.
  - A film or show is recognized by its TMDB, TheTVDB or IMDb id, never by its name. One with none of them is passed over.
  - A list that does not answer changes nothing, and the others are still read. The Schedules page names it.
  - Nothing is asked for before setup is finished.
  - Tests: `a_title_is_not_on_another_list_that_takes_an_id` (`crates/bowerbird/src/followed_lists.rs`), `a_list_id_that_is_another_list_by_now_is_on_no_title` (`crates/bowerbird-wants/src/listed.rs`), `a_list_only_adds_and_never_brings_back_what_a_person_took_away`, `plex_and_trakt_are_read_whole_and_one_that_fails_stops_no_other`, `no_list_is_read_before_setup_ends` (`crates/bowerbird/src/followed_lists.rs`), `a_title_is_found_by_any_of_its_ids_within_its_kind` (`crates/bowerbird-wants/src/listed.rs`)
  - Code: `HadByIds`, `listed::settle`, `listed::ask` (`bowerbird-wants/src/listed.rs`); `read_lists`, `list_saved` (`crates/bowerbird/src/schedule_work.rs`)

## 2. Quality and profiles

- **2.1** A release's quality is what it holds. Bowerbird reads it from the release name and from the size the tracker reports. It covers:
  - source: TV, web, Blu-ray or remux
  - resolution, video codec, HDR, audio and 3D
  - whether the picture is upscaled (4.3)
  - size per film or per episode

  Some names need a rule:
  - `DDPA` reads as E-AC-3. Bowerbird does not tell Atmos apart.
  - `1080i` ranks as 1080p. The quality written in words says `1080i`. The short tags in a list of releases say `1080p`.
  - A group name may hold `&`, as in `-K&L`.

  HDR is two facts: whether the release holds Dolby Vision, and which HDR base it holds. The base is HDR10, HDR10+ or HLG. Pages and answers show both facts, as in "Dolby Vision + HDR10".
  - `DV.HDR` and `HDR.DV` read the same.
  - `HDR10P` means HDR10+. A name that states both HDR10 and HDR10+ holds HDR10+.
  - Dolby Vision alone reads as Dolby Vision with no base.

  When a name states no HDR, the source decides:
  - A 2160p Blu-ray release reads as HDR10, because that is the disc format's base. This covers remuxes, full discs and rips (`BDRip`).
  - A 2160p web release reads as no HDR. So does every release below 2160p.
  - An upscaled release reads as no HDR, even from a 2160p Blu-ray.

  A name that states a kind of HDR, or `SDR`, always wins over the source. For example, `American History X 1998 UNCUT BluRay 2160p Ai MULTi DTS-HD MA 7 1 DD H265-KC` is upscaled and states no HDR, so it reads as no HDR.

  These rules were checked against real files, and exceptions were rare.

  Every answer that compares a release says where its HDR came from: `hdr_from` is `name` or `source`.

  A file on disk never gets HDR from its source, because its headers decide (8.36). A disc image is the exception. Bowerbird never reads its headers, so its source decides, as for a release.
  - Tests: `film_cases`; `show_cases`; `codecs`; `hdr_and_audio`; `three_d_in_every_common_spelling`; `dolby_vision_and_its_hdr_base_read_apart`, `a_dolby_vision_season_pack_with_and_without_an_hdr10_base` (`crates/bowerbird-profiles/tests/group_and_hdr.rs`); `ui/scripts/words.test.ts`; `ddpa_reads_as_e_ac_3`, `ddp_and_dd_read_as_before`, `a_group_with_an_ampersand_reads_whole`, `names_without_a_group_ampersand_read_as_before`, `a_1080i_release_reads_1080_and_interlaced`, `a_1080p_release_reads_as_before`, `a_source_that_overrides_the_height_drops_interlaced` (`crates/bowerbird-profiles/tests/audio_group_interlaced.rs`); `an_interlaced_quality_writes_its_height_with_i`, `a_quality_reads_the_same_on_a_page` (`crates/bowerbird-core/src/words.rs`); `a_2160p_blu_ray_name_silent_on_hdr_reads_hdr10_from_its_source`, `a_name_stating_dolby_vision_or_hdr10_plus_reads_it_from_the_name`, `a_silent_name_off_a_2160p_disc_or_one_stating_sdr_reads_sdr`, `a_file_named_as_a_2160p_blu_ray_silent_on_hdr_reads_none` (`crates/bowerbird-profiles/tests/release_hdr.rs`), `every_reader_compares_with_the_held_file_as_it_is_stored` (`crates/bowerbird-engine/tests/held_side.rs`); `a_disc_image_named_as_a_2160p_blu_ray_silent_on_hdr_reads_hdr10_from_its_source` (`crates/bowerbird-profiles/tests/release_hdr.rs`); `a_name_stating_dolby_vision_or_hdr10_plus_reads_it_from_the_name` (`crates/bowerbird-profiles/tests/release_hdr.rs`), `a_dolby_vision_hdr10p_release_scores_its_hdr10_plus_base` (`crates/bowerbird-profiles/src/compiled_profile.rs`); `an_upscaled_2160p_blu_ray_silent_on_hdr_reads_no_hdr` (`crates/bowerbird-profiles/tests/release_hdr.rs`)
- **2.2** A profile is a list of levels, best first. A release counts as the first level it fits. A level has:
  - a resolution: 2160p, 1080p, 720p, SD or Any. SD is 480p, 576p and a DVD that states no resolution. Any takes every resolution, an unknown one too.
  - a smallest and a largest size, per hour of running time (2.4)
  - optionally, a target size
  - optionally, Remux only
  - optionally, Prefer HDR

  A Level's number reads "Priority 2" on every page, never "Level 2". Where no number is shown, the word is Level. The API, the MCP and the setting keys keep `level`.

  With Remux only on, a level takes only a release whose name says it is a remux or a full disc. It takes no web or TV release, no encode, and none whose name states no source. An x265 encode named `UHD BluRay` is an encode. Only the name decides this, never the size, because many 1080p remuxes are no larger than an encode. With Remux only off, a level takes every release of its resolution and sizes, a remux too.

  Remux only is off unless you set it, and off at every level of a new install (2.7).

  A held file counts as a level by the same rule as a release. At a Remux only level, the source stored with the file must be a remux or a full disc. Any other source does not count, and neither does an unknown one, whatever the size of the file. For example, a 2160p encode of 40 GB an hour does not count as a 2160p Remux only level, so a remux can replace it.

  A held file that fits no level is judged again without the largest sizes. It then counts as the first level that takes it otherwise and whose smallest size it reaches. So a file too large for its level keeps that level, off target. For example, a 2160p file of 32 GB an hour counts as a 2160p level of 3 to 23 GB an hour. Where a comparison shows its size, "max 23 GB/h" stands under it.

  A held file that takes no level even so is below every level, and pages read "Below". It is too small for every level that would take it, or no level takes its resolution and source. No level is stored with a file: it is worked out each time from the file and the profile as they are now.

  A release gets no second try. One over a level's largest size does not fit that level. Only a held file gets one, as an exception to [B4](docs/behavior-principles.md#b4-one-rule-for-every-case), because any release that fits a level would otherwise replace it for no good reason, while the largest size is there to keep oversized releases out.

  A cinema recording fits no level, whatever the profile, and a held one is below every level. That is a camera copy, a telesync, a telecine or a workprint. Bowerbird never takes such a release by itself.

  Sizes follow these rules:
  - The smallest size is at most the largest. The target lies between them, and may equal either.
  - With a target set, an empty smallest size means half the target. An empty largest size means double the target.
  - With no target, size adds no points. When two releases score the same, the larger one wins (4.3).
  - An older version allowed a target above the largest size. Bowerbird removes such a target at start.

  An older version had a Compression setting. Bowerbird removes it at start, and the level takes any release of its resolution and sizes.

  A profile needs at least one level. A save that breaks this rule or a size rule is refused. The Tuner shows the problem at once, at the size you typed or under the levels.

  Prefer HDR is off unless you set it. The 2160p levels of a new install have it on. At such a level, HDR adds points (4.3), but the level still takes a release without HDR. HDR here means HDR10, HDR10+, HLG or Dolby Vision. At a level without Prefer HDR, HDR changes nothing.

  Outside the Tuner, a chosen profile shows its levels below it: name, smallest, target and largest. The name says "remux only" where that is on, such as "2160p remux only", and "prefer HDR" where that is on. Beside a film with a known running time, the numbers are sizes for that film. The page of a film or show gives only a short form with the size for it, such as "1080p, 2.5 GB an episode". Setup's Import gives only the name.
  - Tests: `a_release_meets_the_first_level_of_its_resolution_and_size`; `sizes_are_per_hour_of_running_time`; `levels_need_sane_numbers`, `a_target_is_left_out_or_from_the_smallest_to_the_largest`, `an_older_profile_reads_in_this_shape` (`crates/bowerbird-core/src/profile.rs`); "sizes out of order are refused as the engine refuses them", "a Profile with no Level is refused as the engine refuses it" (`ui/scripts/tuner.test.ts`); `a_cinema_recording_is_always_refused`; `a_level_without_a_target_has_no_on_target_zone`; `a_remux_only_level_takes_a_release_or_a_held_file_by_its_source_alone`, `a_held_file_over_a_max_keeps_the_level_and_one_under_every_min_is_below`, `any_stops_wanting_better_once_it_holds_a_file` (`crates/bowerbird-profiles/src/compiled_profile.rs`); `hdr_scores_where_the_level_prefers_it_and_its_base_scores_nothing` (`crates/bowerbird-engine/src/decide/choice.rs`)
  - Waits on #14: a local run, by hand
  - Code: `CompiledProfile::fit`, `CompiledProfile::fit_held` (`bowerbird-profiles/src/compiled_profile.rs`); `Profile::validate`, `Level::prefer_hdr` (`bowerbird-core/src/profile.rs`); `LevelResolution::takes`, `rewrite_older` (`bowerbird-core/src/profile.rs`); `LevelRow` (`ui/src/pages/Tuner.tsx`); `levelRefusals` (`ui/src/tuner.ts`); `ProfileLevels`, `levelBrief` (`ui/src/profile-levels.tsx`); `ProfileSelect` (`ui/src/profile-select.tsx`); `pre_release`, `CompiledProfile::fit` (`bowerbird-profiles/src/compiled_profile.rs`)
- **2.3** A release replaces a file only when it is better, and the score decides that. How the release was found makes no difference: this one rule holds for a feed and for every search (3.3). Only a release you pick (4.8) and Replace in Library Doctor (8.48) go past it. Bowerbird scores the release and the file by the same points (4.3). The points for the level, the language and the distance from the target size are all part of the score.
  - From a higher level, any higher score is better.
  - Otherwise, the release must score at least the upgrade threshold more than the file.

  The upgrade threshold is `scoring.films_upgrade_threshold` for films and `scoring.shows_upgrade_threshold` for shows. Each is 200 unless set, and at least 1.

  This one test covers every case. A file on target gets no protection, and a file at a level with no target gets none either. A smaller copy is judged like a larger one. HDR has no exception. For example, a 23 GB 2160p copy does not replace a 22 GB one, because its size adds only a few points. Dolby Vision alone (+50) does not replace HDR10.

  Each level above the lowest adds 5,000 points unless set. So a higher level wins unless other points outweigh it.

  A few cases come before the score:
  - Bowerbird never takes a release that fits no level by itself, however long nothing else appears. You can still pick one (4.8).
  - A release in a language not on `engine.languages` (4.12) is never better.
  - The same file (2.21), a picked file (4.9) and a Locked one (2.10) are kept.
  - A release that fits a level, in a language on the list, replaces a file below every level (2.2), whatever the scores. The cases above still come first.

  The file is scored from what it is:
  - Its resolution, HDR and tracks come from its headers (8.1, 8.36). Its source, and whether it is a remux, come from its name.
  - Language comes from its audio tracks when they state every language. If not, it comes from the release name, or from the file's own name when no release is known. A language not on the list adds no points.
  - The file keeps the tracker it came from, and that tracker's points count for it. A file found on disk has no known tracker until Bowerbird recognizes its release (2.21) or an import names it (8.7). Until then, tracker points count for neither side.
  - It is upscaled when its release name says so. For a file found on disk, its own name decides.
  - `full_season` counts for neither side, because an episode is no better for coming in a pack (4.5).
  - Tests: `better_is_a_higher_level_or_a_score_higher_by_the_margin` (`crates/bowerbird-engine/src/decide.rs`); `without_a_target_a_higher_level_still_replaces`; `a_file_on_target_is_replaced_by_a_copy_scoring_100_more_and_kept_by_99`, `an_hdr_copy_less_than_100_above_a_file_without_hdr_does_not_replace_it`, `films_and_shows_each_use_their_own_upgrade_threshold`, `a_higher_level_replaces_a_lower_one_unless_a_penalty_outweighs_it`, `without_a_target_the_score_and_the_minimum_increase_decide` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `a_tried_upgrade_threshold_decides_which_rows_replace_the_held_file` (`crates/bowerbird-engine/tests/release_rank.rs`); `inside_a_level_a_language_with_more_points_betters_the_file_and_one_with_fewer_does_not`, `a_higher_level_betters_a_file_in_a_language_with_more_points`, `the_language_is_its_own_row_of_every_score` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `the_language_with_more_points_wins_among_similar_releases`, `a_quality_gap_larger_than_the_languages_points_gap_wins`, `a_language_beside_another_scores_as_it_does_alone` (`crates/bowerbird-profiles/src/rank.rs`); `an_upgrade_reads_the_files_language_and_the_titles_own` (`crates/bowerbird-profiles/src/release_explain.rs`); `at_a_level_and_language_a_trackers_number_adds_to_the_score` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `a_preferred_trackers_copy_replaces_anothers_and_its_file_is_not_replaced_for_its_size` (`crates/bowerbird-engine/tests/tracker_rules.rs`), `a_film_goes_from_wanted_to_placed_across_a_restart` (`crates/bowerbird-engine/tests/flow.rs`); `outside_the_tolerance_a_release_scoring_higher_by_the_margin_replaces` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `a_done_wants_file_takes_one_scoring_higher_by_the_minimum_increase` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `a_done_film_off_target_reads_off_target_and_takes_one_on_target`, `a_done_film_on_target_or_with_no_target_is_done_and_never_searched` (`crates/bowerbird-engine/tests/better_copies.rs`), `every_reader_gives_one_verdict_and_reason_for_the_tolerance` (`crates/bowerbird-engine/tests/readers_agree.rs`), `an_hdr_copy_replaces_a_file_without_hdr_on_target`, `a_held_file_not_read_yet_is_scored_from_its_name`, `a_held_file_whose_header_read_failed_is_scored_from_its_name` (`crates/bowerbird-engine/tests/choosing.rs`); `says_when_hdr_decided` (`crates/bowerbird-profiles/src/release_explain.rs`); `on_either_side_of_the_target_the_score_decides_an_upgrade` (`crates/bowerbird-engine/tests/held_side.rs`); `a_proper_of_what_is_held_is_not_better` (`crates/bowerbird-engine/src/decide.rs`); `a_file_is_replaced_by_a_score_higher_by_the_threshold`, `a_capture_scores_300_less_and_is_taken_when_it_is_best_or_alone`, `a_held_file_is_replaced_for_its_language_by_points_inside_its_level`, `a_held_file_is_replaced_for_hdr_by_the_score_alone`, `an_upscaled_release_loses_to_any_other_4k_and_beats_1080p` (`crates/bowerbird-engine/src/decide/choice.rs`); `a_held_files_language_is_read_from_its_release_or_its_own_name`, `an_upscaled_release_on_target_betters_a_held_4k_file_far_off_target` (`crates/bowerbird-engine/tests/choice_readers.rs`); `a_locked_titles_file_is_kept_though_a_release_is_better` (`crates/bowerbird-engine/tests/choosing.rs`); `on_target_is_within_the_tolerance` (`crates/bowerbird-profiles/src/compiled_profile.rs`)
  - Code: `CompiledProfile::upgrade`, `CompiledProfile::score`, `Score::replaces`, `Scoring::upgrade_threshold` (`bowerbird-core/src/points.rs`), `ScoringSettings`, `Provenance`; `MediaFile::hdr_unread` (`bowerbird-library`); `decide::betters`, `Offered`, `held_file` (`bowerbird-engine`); `media_file::record_placed` (`bowerbird-library`)
- **2.4** A level's sizes are per hour of running time, so one level fits a short episode and a long film.
  - When a running time is not known, Bowerbird counts 120 minutes for a film and 45 for an episode.
  - A release whose tracker gives no size fits only a level with no sizes set.
  - A season pack is measured over every episode of its season, even when Bowerbird takes only some of them. This also holds when the pack follows another episode order.
  - Each file placed from a pack gets a share of the pack's size, by its running time. So the check after download and later upgrades see the same size per hour as when the pack was chosen.
  - A release refused because it holds the wrong episodes is measured over the episodes it names. If one of their running times is unknown, the release shows its size and no size per hour.
  - Tests: `nothing_outside_every_levels_range_meets_one`, `on_target_is_within_the_tolerance`, `a_level_without_a_target_has_no_on_target_zone` (`crates/bowerbird-profiles/src/compiled_profile.rs`); `running_time_sums_and_says_when_it_was_assumed` (`crates/bowerbird-profiles/src/running.rs`); `a_release_for_other_episodes_reads_its_own_size_per_hour` (`crates/bowerbird-engine/tests/size_per_hour.rs`); `a_pack_under_another_orders_season_is_measured_over_every_episode_it_holds`; `a_pack_under_another_order_is_measured_over_that_orders_season_alone` (`crates/bowerbird-engine/src/decide.rs`); `a_pack_taken_for_two_of_ten_episodes_gives_each_file_a_tenth` (`crates/bowerbird-engine/tests/size_per_hour.rs`)
  - Code: `CompiledProfile::fit`, the on-target test; `Running::of` (`bowerbird-profiles/src/running.rs`); `own_measure`, `pack_parts`, `measured_over` (`bowerbird-engine/src/decide.rs`)
- **2.6** Bowerbird judges a downloaded file by what it measures, not by what its release claimed. Before placing the file, it refuses the release for its quality in three cases:
  - The file fits no level of the profile.
  - The file fits a lower level than the release claimed.
  - The file is no better than the file it would replace (2.3).

  None of these cases applies to a release you picked (4.8).

  A refused release is not taken again for that film or those episodes, unless you clear the refusal with Forget and search (7.11). In a season pack, only the episodes that are no better are refused. They keep their files, and Bowerbird places the rest of the pack (4.5).

  HDR is measured from the file's headers, as a scan reads it (8.1). A release that claimed HDR is not refused just because its file has none. With no file held, Bowerbird places it. With a file held, it must still be better without the HDR points. So a release taken only for its HDR is refused.
  - Tests: `a_release_claiming_hdr_whose_file_has_none_leaves_a_held_file_it_does_not_better`, `a_release_claiming_hdr_whose_file_has_none_is_judged_as_measured`, `under_prefer_hdr_an_hdr_copy_replaces_a_file_whose_headers_state_no_color_by_score` (`crates/bowerbird-engine/tests/choosing.rs`); `a_file_is_held_at_the_level_it_measured_not_the_one_claimed`; `a_file_below_the_level_its_release_claimed_is_refused_and_never_taken_again`; `a_replacement_that_measures_no_better_than_the_file_held_is_refused`; `a_replacement_is_judged_over_the_running_time_of_the_file_held` (`crates/bowerbird-engine/tests/choosing.rs`); `a_pack_places_only_the_episodes_it_betters_and_keeps_the_rest` (`crates/bowerbird-engine/tests/pack_against_held.rs`); `a_file_on_target_is_replaced_by_a_copy_scoring_100_more_and_kept_by_99`, `a_level_without_a_target_has_no_on_target_zone`, `a_held_file_over_its_max_is_replaced_by_score_and_one_below_by_any_level` (`crates/bowerbird-profiles/src/compiled_profile.rs`); `a_target_cleared_while_collecting_an_upgrade_takes_nothing` (`crates/bowerbird-engine/tests/choosing.rs`); `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file` (`crates/bowerbird-engine/tests/flow.rs`); `a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched`; `a_canceled_wants_file_wants_no_better_and_is_never_upgraded`; `an_open_wants_file_off_target_is_never_searched_and_a_feed_replaces_it`; `no_timer_finds_a_held_episode_a_better_copy_and_an_ask_does`; `a_done_wants_file_meeting_no_level_takes_any_level_from_a_feed_only` (`crates/bowerbird-engine/tests/better_copies.rs`)
  - Code: `CompiledProfile::upgrade`, `wants_better`; the Profile lives on the Title (`title_set_profile`); `falls_short`, `refuse_no_better`, `held_file` (`bowerbird-engine/src/engine.rs`)
- **2.7** A new install starts with five profiles. Setup saves them once. After that they are ordinary profiles: you can edit, rename or remove each one, and none comes back. The sizes of each one's own level are the smallest, target and largest, in GB an hour:
  - 2160p-lossless: 20, 40 and 70
  - 2160p-compressed: 3, 9 and 23
  - 1080p-lossless: 7, 20 and 30
  - 1080p-compressed: 0.8, 3.3 and 12
  - any: every resolution up to 200, with no target

  Each profile but `any` also takes the resolution below, until the better one is out. 2160p-lossless and 1080p-lossless first take their own resolution at smaller sizes. Remux only is off at every level (2.2), so size alone tells the levels of one resolution apart. Setup does not ask about this. An install set up when it did keeps its profiles as they are. A profile added in the Tuner from one of these starts with its own level alone, and you can add a lower one yourself. A film that is out only below its profile's lowest level waits.

  Each user has a default profile, and a new request starts on it.
  - Until you choose a default, it is 2160p-compressed. If that profile is gone, it is 4k-web, and after that the first profile by name.
  - You change it in the Tuner under General. An agent changes it with `new_want_profile_set`.
  - Picking another profile for one request leaves the default as it is.
  - Every open page shows a new default at once, and every list of profiles marks it Default.

  An install set up by an older version keeps its profiles, and every film and show keeps its own. Add Profile then offers the new ones under Not here (2.18). The first start after the update does this once:
  - It saves the profiles the older version had built in and you had not saved: 4k-web, 4k-bluray, 1080p-web, 1080p-bluray and any. It changes no saved profile.
  - It renames 1080p to 1080p-web, with your edits. Everything that used 1080p follows. If you already had a 1080p-web, both stay as they are, and an unsaved 1080p stays only if something uses it.
  - It keeps 4k if you had saved it, or if a film, a show or a user's default uses it. Otherwise 4k is gone.
  - Tests: `shipped_profiles_compile`; `the_shipped_levels_go_by_size_whatever_the_name_says` (`crates/bowerbird-profiles/tests/shipped_sizes.rs`); `the_1080p_level_takes_a_small_web_episode`; `under_the_default_a_half_hour_web_episode_of_600_mb_is_taken`, `a_1080p_re_encode_and_a_remux_stay_refused`, `web_and_blu_ray_rank_first_each_under_its_own_profile`, `a_stored_profile_with_the_old_1080p_level_judges_as_before` (`crates/bowerbird-profiles/tests/shipped_sizes.rs`); `a_4k_release_meets_4k_bluray_level_1_from_18_gb_an_hour_and_level_2_below`, `a_4k_bluray_level_1_release_replaces_a_held_level_2_file`, `a_4k_bluray_level_2_file_on_target_is_kept_against_a_level_2_copy_scoring_less`, `under_4k_bluray_a_film_with_only_1080p_out_takes_it` (`crates/bowerbird-profiles/tests/shipped_sizes.rs`), `a_held_4k_bluray_level_2_file_on_target_still_wants_better` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `a_first_want_starts_on_2160p_compressed` (`crates/bowerbird/src/new_want_profile.rs`), `a_title_on_4k_preferred_reads_and_moves_to_4k_web` (`crates/bowerbird/tests/kept_state.rs`); `titles_on_1080p_follow_it_to_1080p_web`, `a_1080p_web_saved_before_the_upgrade_keeps_its_edits`, `an_edited_1080p_becomes_1080p_web_with_its_edits`, `a_4k_in_use_stays_with_its_level`, `a_shipped_profile_removed_or_renamed_stays_gone` (`crates/bowerbird/src/setup_profiles.rs`); `the_default_is_2160p_compressed_else_an_older_installs_4k_web_else_the_first_by_name` (`crates/bowerbird-profiles/src/profiles.rs`)
  - Code: `shipped_profiles`, `profiles_at_setup`, `older_profiles` (`bowerbird-profiles/src/shipped_profiles.rs`); `Quality::is_remux_or_disc` (`bowerbird-core/src/parsed_release.rs`), `Level::takes` (`bowerbird-core/src/profile.rs`), the YAML in `crates/bowerbird-profiles/profiles/`; `Profiles::get`, `Profiles::default_profile`; `setup_profiles::run` (`bowerbird/src/setup_profiles.rs`)
- **2.8** A new profile for a film or show takes effect as soon as it is saved.
  - Bowerbird judges the releases it was choosing among again, and takes the best at once. This includes releases a feed brought that were not judged yet.
  - It searches at once for anything missing and for better copies of the files you hold (3.3), in every season of a show. This holds for an open and a done request, and also when the files already meet the new profile.
  - It judges a running download again (2.13).

  Asking again searches the same way when that reopens a done request and adds nothing to it. So does asking again for a removed or canceled film or show whose files are all here.

  Turning on a season searches that season alone, and never the files of the others.

  A profile change queued as a Task searches inside its Task (8.39). So does a change of many films and shows, unless you switch its searches off (8.40). A saved edit to the profile itself asks first (2.20).
  - Tests: `a_profile_change_while_choosing_takes_the_best_at_once`; `a_new_profile_wanting_a_higher_level_searches_a_held_file_at_once`; `reopening_a_done_want_searches_its_file_at_once`; `a_profile_change_while_missing_searches_at_once`; `a_profile_picked_just_after_placing_goes_to_the_title`; `a_new_profile_met_by_the_held_file_searches_and_the_points_decide`; `a_held_titles_collecting_upgrade_is_judged_again_under_a_new_profile`; `title_set_profile_searches_a_wanted_title` (`crates/bowerbird-engine/tests/choosing.rs`); `asking_with_another_profile_keeps_a_done_want_done`; `title_set_profile_refuses_a_profile_for_a_title_with_no_want_and_no_file` (`crates/bowerbird-engine/tests/asked_again.rs`); `a_done_film_below_its_profile_wants_better_and_each_new_ask_searches_at_once` (`crates/bowerbird-engine/tests/held_below_profile.rs`); `title_set_profile_searches_at_once_outside_the_queue` (`crates/bowerbird-engine/tests/profile_searches.rs`); `a_season_turned_on_is_searched_alone_and_a_new_profile_searches_every_season` (`crates/bowerbird-engine/tests/title_update.rs`)
  - Code: `Engine::set_profile`, `Engine::set_title` (`bowerbird-engine/src/engine.rs`); `job::choosing_or_unjudged` (`bowerbird-engine/src/job.rs`)
- **2.9** A held file is good enough, or it wants better. It wants better when any of these is true:
  - It is below every level of the profile (2.2).
  - It counts as a level that is not the first.
  - It is off target. That means its size is further from the level's target than the profile's `tolerance` allows, which is 20% unless set and must be under 100%. At a level with no target, a file is never off target.

  Points never make a file want better. The language and HDR are only points (4.12), so a file does not want better for either. A picked file (4.9) and a Locked one (2.10) never want better.

  Wanting better does not decide what may replace the file. The score does (2.3), for an open and a done request, whether the file wants better or not. So a copy in a language with fewer points can still replace a file, when its other points put it far enough ahead.

  A file off target keeps its request from being done (1.6). The request then reads In Library but stays open.

  Bowerbird never replaces a file whose request was canceled, or one never requested, unless you ask for it.
  - Tests: `levels_need_sane_numbers` (`crates/bowerbird-core/src/profile.rs`); `a_file_in_a_language_with_fewer_points_is_bettered_by_the_most`; `a_file_is_replaced_for_its_language_by_points_alone` (`crates/bowerbird-profiles/src/compiled_profile.rs`); `a_start_drops_the_language_switch_of_an_older_build` (`crates/bowerbird/src/scoring_rewrite.rs`); `an_open_wants_file_in_a_language_with_fewer_points_takes_the_most_from_a_feed`, `a_done_wants_file_in_a_language_with_fewer_points_takes_the_most_from_a_feed` (`crates/bowerbird-engine/tests/choice_readers.rs`); `a_held_file_is_replaced_for_its_language_by_points_inside_its_level` (`crates/bowerbird-engine/src/decide/choice.rs`)
  - Code: `CompiledProfile::wants_better`, `upgrade`; `judge_held` (`bowerbird-engine/src/engine.rs`)
- **2.10** Lock means no upgrades. No release replaces a file of a Locked film or show, whatever its level, score or size, and none of its files wants better (2.9). What is missing is searched for and downloaded as for any other film or show (3.2).

  Lock is not a way to stop a search:
  - To stop searching for episodes, take out their season or turn off New episodes (1.3).
  - To stop searching for a missing film, turn off Wanted (1.5).

  Three things still replace a file:
  - You pick a release yourself (4.8). Choose works as it does on any other film or show, marks the release it recommends, and gives no warning about the Lock.
  - The file is broken, such as a download that never finished. It counts as missing (8.1).
  - You mark the file Replace in Library Doctor (8.48).

  The film or show stays Locked after each of these, and keeps its profile.

  Locking stops an upgrade already under way. One waiting to search or searching ends, and does not count as failed. One downloading ends, and its download is let go. A release you picked goes on.

  Unlocking lets upgrades start again. It searches at once for better files, and only for those.

  You set Locked in three places:
  - With the switch on the page of the film or show, which takes effect on Save.
  - With the Locked column in Organize (8.40). Apply queues one `title.set_locked` Task for each film or show (8.39).
  - Through an agent.

  A Locked film or show says Locked on its card in the Library, and the Library can show only those. One that is not Locked shows no word.
  - Tests: `locked_keeps_the_profile_and_the_want` (`crates/bowerbird-engine/tests/held_picks.rs`); `upgrades_turned_on_with_a_profile_search_once_with_a_want_or_none` (`crates/bowerbird-engine/tests/locked_upgrades.rs`); `one_broken_episode_of_a_locked_show_is_fetched_again_alone` (`crates/bowerbird-engine/tests/fetched_again.rs`); `a_locked_titles_file_is_kept_though_a_release_is_better` (`crates/bowerbird-engine/tests/choosing.rs`); `unlocking_3_titles_through_the_queue_ends_with_the_3_searches_planned` (`crates/bowerbird-engine/tests/profile_searches.rs`); `unlocking_a_show_searches_only_for_better_files_and_keeps_a_pick` (`crates/bowerbird-engine/tests/locked_upgrades.rs`); `unlocking_under_a_spent_quota_owes_nothing_for_a_missing_film_and_keeps_a_pick` (`crates/bowerbird-engine/tests/quota_spent.rs`); `a_locked_title_is_searched_only_for_what_is_missing` (`crates/bowerbird-engine/tests/library_search.rs`); `an_old_stored_title_reads_locked`, `no_locked_or_picked_file_is_offered_for_an_upgrade` (`crates/bowerbird-wants/src/want.rs`); `an_old_stored_reason_reads_locked` (`crates/bowerbird-core/src/comparison.rs`); `a_show_set_locked_wants_nothing_better_and_is_never_searched`, `a_pack_is_taken_for_every_episode_unless_the_show_is_locked`, `a_locked_show_held_whole_is_never_searched`, `an_upgrade_searching_when_its_show_is_locked_ends`, `an_upgrade_running_when_its_show_is_locked_ends` (`crates/bowerbird-engine/tests/locked_upgrades.rs`)
  - Code: `want::set_title_in`; `Engine::set_title`, `Engine::locked_searches` (`bowerbird-engine/src/engine.rs`); `TitleSetLocked` (`bowerbird-engine/src/task_handlers.rs`); `TitleRecord::locked` (`bowerbird-wants/src/want.rs`); `want::wants_none` (`bowerbird-wants/src/want.rs`); the Locked switch of `TitleLines` (`ui/src/title-lines.tsx`); `title.locked` (`ui/src/hints.ts`); `want::kept_as_is` and `want::is_kept_as_is`, read by `judged_of` and `judge_held` (`bowerbird-engine/src/engine.rs`); `stop_reason`, `stops_now` (`bowerbird-engine/src/engine.rs`)
- **2.11** A film or show in the library that was never asked for can be given a profile on its page. That asks for what it already holds, under that profile: the film, or each season of the show that is held whole. A show with no whole season is refused until you choose its seasons. Bowerbird then searches at once, as for any new profile (2.8).

  None is not a profile. A profile can be changed but not taken away. Lock the film or show to stop upgrades (2.10), or cancel its request (1.4). One from an older version may have no profile. It reads Not set until you give it one.
  - Tests: `a_profile_for_a_held_film_asks_for_it_and_none_takes_it_away` (`crates/bowerbird-engine/tests/held_picks.rs`); `title_set_profile_refuses_a_profile_for_a_title_with_no_want_and_no_file` (`crates/bowerbird-engine/tests/asked_again.rs`)
  - Code: `Engine::set_title`; `want::ask_held_in` (`bowerbird-wants/src/want.rs`)
- **2.12** A profile's name on the Tuner is a field, for any profile that loads (2.14). A new name is saved with the page's other changes (2.20). An empty name and a name another profile has are refused at the field.

  Everything that uses the profile follows the new name:
  - every film and show on it
  - each user who has it as their default

  A rename changes no level, and Bowerbird does not judge running downloads again for it.

  An agent renames a profile with `renamed_from` in `settings_save`. Only an agent can set a profile's description.

  Your own default profile is `profiles.default` in the Tuner's General. It is saved with the page's other changes.
  - Tests: `a_renamed_profile_keeps_its_titles_and_the_default` (`crates/bowerbird/src/settings_save.rs`); "a new name is a change, sent with the Profile's other edits and the name it had", "the default is a change of its own", "a name is refused when empty or another Profile's" (`ui/scripts/tuner.test.ts`)
  - Code: `Change::renamed_from`, `Config::rename_with` (`bowerbird-settings/src/config/items.rs`); `want::rename_profile` (`bowerbird-wants/src/want.rs`); `rename_new_want_profile` (`bowerbird-auth/src/user.rs`); `rename_profile` (`bowerbird-engine/src/job.rs`); `General`, `ProfilePanel` (`ui/src/pages/Tuner.tsx`); `rename`, `changesOf`, `nameRefusal` (`ui/src/tuner.ts`)
- **2.13** A profile change can rule out a download that is still running. Two things count as a change: a film or show gets another profile, or someone saves new levels for its profile and starts the searches of that save (2.20). Bowerbird then judges the running download again. Without those searches the download ends as if nothing changed. An edit to anything but the levels does not do this. The Tuner says before the save how many running downloads the edit rules out (2.20).

  Bowerbird searches for another release right away, once. When one fits, Bowerbird cancels the ruled-out download and takes that one. The canceled release is not blocked.

  When none fits, or when the download must finish (5.47), the download keeps running and the film or show is marked `search_again` (5.47). Until the download ends, a feed can still bring a release that replaces it, unless it must finish.

  A release you picked is never replaced this way.

  The `title_update` plan of a new profile names the running downloads that profile rules out, and so does the page before you save (1.40).

  A restart judges no download again. A profile file changed by hand while Bowerbird was down is loaded like any other.
  - Tests: `a_profile_change_ruling_out_a_running_download_replaces_it_with_one_known`; `a_profile_changes_plan_names_the_running_download_it_rules_out`; `a_change_that_still_takes_a_running_download_keeps_it`; `a_ruled_out_download_with_nothing_else_stays_flagged_until_a_feed_brings_one`; `a_restart_judges_a_replacement_under_the_profile_its_release_never_fit` (`crates/bowerbird-engine/tests/download_faults.rs`); `a_pick_out_of_a_running_pack_leaves_it_the_rest_across_a_restart` (`crates/bowerbird-engine/tests/pick_scope.rs`); `a_profile_edit_keeps_a_running_pick`
  - Code: `Engine::ruled_out`, `Engine::replace_ruled_out` (`bowerbird-engine/src/engine.rs`), `Engine::ruled_out_by_edit`, `Engine::rules_out`, `tuning_save::joint_check` (`bowerbird/src/tuning_save.rs`)
- **2.14** A profile in use cannot be removed. A save refuses to remove a profile a film or show has. The refusal gives their count and names up to five.

  Every profile has a bin on the Tuner. For a profile in use the bin's dialog gives the save's own reason and deletes nothing. The Tuner does the same for your default profile, though the save itself does not check that.

  No film or show is left on a missing profile. A film or show given a profile while a save removes that profile is refused.

  A profile file that Bowerbird cannot accept at start is no profile until it is fixed. The Tuner marks it Invalid or Not valid YAML beside its name. The line under it names the wrong field and gives the reason.
  - Tests: `removing_a_profile_a_title_has_is_refused_and_the_title_keeps_it`, `profile_list_serves_the_refusal_the_save_gives` (`crates/bowerbird/src/settings_save.rs`); "a Profile offers Remove only where it works" (`ui/scripts/tuner.test.ts`); `title_create_lands_on_no_profile_removed_after_its_check` (`crates/bowerbird-wants/src/operations.rs`)
  - Code: `Config::refuse_delete_in_use`, `Config::delete_refused` (`bowerbird-settings/src/config/items.rs`); `profile_in_use` (`bowerbird-wants/src/want.rs`); `recheck_profile` (`bowerbird-wants/src/operations.rs`); `ItemTrouble` (`ui/src/common.tsx`); `ProfilePanel` (`ui/src/pages/Tuner.tsx`); `removalOf`, `changesOf` (`ui/src/tuner.ts`)
- **2.18** Settings > Tuner is where you set the profiles, the points and each tracker's points. Its head shows how many films and shows in Fitting would get another pick (2.19), then Preview (2.20). The page has these parts, in this order:
  - Scoring: each kind of points (4.3) and the two upgrade thresholds (2.3).
  - Tracker Priority: each tracker's points for films and for shows. Languages stands beside it, with each language and its points.
  - General: `scoring.wait_for_better` (4.6) and `profiles.default`, your own default profile (2.12).
  - Profiles: each profile with its name, its tolerance, its levels and a bin (2.14).
  - Fitting: real films and shows ranked under these values (2.19).

  A number that adds points shows its sign, such as +200.

  Each level is one row:
  - Priority is its place, and 1 is taken first. Arrows move a level up or down. Any order of resolutions is allowed, and a new level goes last.
  - Resolution, a Remux only tick, Smallest, Target, Largest and a Prefer HDR tick are its settings (2.2).
  - Range draws the sizes, the target and the tolerance around it on one scale. The scale is logarithmic, from 0.5 to 50 GB an hour. A size outside it stands at its end.
  - Two columns show the size the level aims for in a file of 30 and of 90 minutes. That is its target, or its largest size when it has none. The smallest and the largest show on hover.

  Add Profile, beside Profiles, opens a dialog for a new profile, which starts with the levels of another one. Under Not here, it also offers each profile a new install has and this one lacks.
  - Tests: "a Level's track", "a file's sizes" (`ui/scripts/level-range.test.ts`); "a Level moves one place" (`ui/scripts/tuner.test.ts`)
  - Code: `Tuner` (`ui/src/pages/Tuner.tsx`), `ui/src/tuner.ts`, `ui/src/level-range.ts`, `RangeTrack`, `SizeFor` (`ui/src/range-track.tsx`), `MoveArrows` (`ui/src/move-arrows.tsx`)
- **2.19** Fitting shows what your Tuner values would pick, before you save them. It writes nothing, takes nothing and changes no request.

  Which films and shows it lists:
  - It offers the 10 films and shows added last (1.11). The search box adds another one from the library by name, and a bin takes it off again.
  - Enter adds the one whose name matches exactly, or the only one offered. Otherwise the page says No Title named, with your text.

  How it ranks:
  - Every edit ranks each film and show again, once you stop typing for 0.4 seconds. An edit asks no tracker.
  - The ranking is the engine's own (`release_rank`), over the last search of each film or show. So a value you try ranks exactly as it will once saved. The page computes no score.
  - A film or show is marked when its pick differs from what the saved values pick. The same release name from another tracker counts as different.
  - The count in the Tuner's head covers only films and shows that were searched before. With none, no count shows.
  - While a level is refused (2.2), you cannot press Preview, and Fitting keeps its last scores.

  When it searches:
  - Opening the page searches nothing. Opening a film or show asks once for a search. The search runs only when no full search was made in the last 12 hours, whatever made it (3.42). A job's search counts as full once one tracker answered it.
  - The search asks every tracker used for that film or show whose Adapter has a search, at each tracker's pace. It covers a film whole, or a show's newest season with an episode out.
  - A second ask joins the search under way. The search goes on when the page closes. A restart ends it.
  - A spinner shows meanwhile, and the ranking updates when the search ends.
  - A search that cannot run shows its error. When a tracker fails, each tracker's answer shows (3.23). The next ask then searches again.

  What an open film or show lists:
  - It lists the ten best scores, highest first. The pick always has a row among them. The held file is the first line, over the others.
  - Each row shows the release's name, tracker, size, seeders, quality tags and score. A changed value shows the old score, then the new one.
  - The held file reads Your file. The pick reads Recommended.
  - A refused release has a score too. Its row is dimmed and shows the reason.
  - A click on a release shows each part of its score and the total.
  - When the search found nothing, the list says Nothing.
  - Tests: `a_tried_number_or_profile_ranks_as_it_does_once_saved`, `a_card_searches_a_title_never_searched_once_and_its_search_stands_12_hours`, `asks_answer_before_their_one_search_ends_and_it_outlives_them`, `a_failed_search_is_not_kept`, `only_a_jobs_search_stands_when_a_tracker_failed`, `a_search_stands_without_a_tracker_that_has_no_search`, `a_pick_moved_to_the_same_name_on_another_tracker_differs`, `every_row_is_scored_and_the_held_file_is_its_releases_row_or_its_own` (`crates/bowerbird-engine/tests/release_rank.rs`); "a list shows ten by score, the held and the recommended among them where their scores put them" (`ui/scripts/release-pick.test.ts`)
  - Code: `Engine::rank_releases`, `Engine::tuner_search`, `Engine::start_tuner_search` (`bowerbird-engine/src/release_rank.rs`); `last_search::of_title` (`bowerbird-engine/src/last_search.rs`); `Engine::tuner_answers` (`bowerbird-engine/src/pick.rs`); table `last_search_result`; `RankedBy`, `judge` (`bowerbird-engine/src/pick.rs`); `TitleSort::Added` (`bowerbird-wants/src/want.rs`); `rankInput` (`ui/src/tuner.ts`); `topRows` (`ui/src/release-pick.ts`)
- **2.20** The Tuner saves through its Preview dialog, which first shows what the save would lead to. The dialog reads Calculating… until the numbers are known, for at least 1 second, and Save waits for them. Apply and Search in Organize (8.40) wait the same way. Then the Tuner's Preview shows:
  - how many running downloads the save rules out (2.13)
  - about how many films and shows the save's searches replace a file of. Each file is listed beside the release that would likely replace it, with both sizes, both scores and the date of that search.
  - about how many films and shows are searched
  - how many films and shows were never searched, so the estimate leaves them out

  When there is nothing to show, it says Nothing is searched or replaced. The estimate uses the last search of each film and show, however old (3.42). It asks no tracker.

  The switch Start searches and replacements is on when the dialog opens. It shows only when the save has something to search for or a download to rule out. With it on, Save queues a search of each of those films and shows (8.39) and looks for another release for each download it rules out. With it off, Save searches nothing and leaves the downloads alone, and the Tuner may then offer a search of the library (3.43). An agent's save always leaves it off, and one that asks for the searches is refused. Cancel saves nothing, and your edits stay on the page.

  A refused value shows its reason at its field, and nothing is saved. A refusal with no field on the page shows at the top. Leaving the page with unsaved changes asks Leave without saving? first.

  In Settings, only lists (1.43) also have a Preview. Every other form there saves at once.
  - Tests: `a_number_offers_only_the_films_whose_file_it_lets_be_replaced`, `a_profile_save_searches_nothing_and_offers_each_title_under_it_once`, `a_plan_lists_the_replacements_the_last_searches_hold`, `a_profile_save_with_its_searches_on_searches_each_title_and_an_agent_may_not` (`crates/bowerbird/src/tuning_save.rs`); "a plan reads as estimates, the Titles never searched apart, what is hardest to undo first, and an empty one has no rows", "the switch that starts the searches shows only for a save that searches or rules out a download" (`ui/scripts/preview.test.ts`)
  - Code: `SettingsSaveInput::plan`, `Joint` (`bowerbird-settings/src/config/operations.rs`); `Engine::tuning_work`, `Engine::estimate` (`bowerbird-engine/src/tuning.rs`); `tuning_save::joint_check` (`bowerbird/src/tuning_save.rs`); `previewed`, `PreviewDialog` (`ui/src/preview-dialog.tsx`)
- **2.21** A release that is the very file you hold never replaces it, whatever its score or tracker. Bowerbird checks this before any score. So a file is not downloaded again only because a tracker you prefer has it too. A different release from that tracker is judged by its score as usual (2.3).

  A file Bowerbird placed is the same as a release when any of these match what it kept (5.45):
  - the info hash
  - the tracker's own id for the release
  - the release name, at a size within 0.5%. Dots, spaces and capitals do not matter. The 0.5% is there because some trackers list a size to three digits only. When the tracker gave no size, the exact name on the same tracker is enough.
  - the same letters and digits in the release name on another tracker, at a size within 4%. One tracker may pack an upload with its sample, and another without it or in archives. On the same tracker the limit stays 0.5%: the same name at another size is a new encode, a different file.
  - the exact length of a video in the torrent, when its file list is known

  For a file found on disk or imported, the exact length decides first. It is the release when a video in the torrent has the same length, to the byte. A listed size equal to the file's also settles it.

  To learn those lengths, Bowerbird reads the torrent's file list, at one of two times:
  - During a search, when the listed size is within 0.1% of the size of a file found on disk, and nothing known about the file contradicts the release name. That covers resolution, source, HDR and language.
  - Once a release is chosen to replace a file, before anything is downloaded. This finds the file held in a release with many extras, in a season pack, and in an episode listed alone. If the release turns out to be the file held, it is not taken and Bowerbird chooses again. A pack is then taken only for the episodes it still fills or betters (4.5). A release you pick is taken as you picked it.

  These rules hold for both:
  - Reading the list downloads the torrent file once. Nothing goes to a download client, and nothing is announced. Bowerbird keeps the list.
  - Until a list read during a search is known, the release reads Same file?, and Bowerbird neither recommends nor takes it.
  - A magnet, or a torrent with no video in its list, gives no length. The release name stored for the file then decides, such as the one Radarr or Sonarr grabbed it under, by the name and size rules above. With no name stored, or another name, the score decides.
  - A season pack is the held files when its list holds every one of them.

  A file recognized this way takes the release's name, tracker and missing facts. Its page marks them Inferred, with what told Bowerbird. The tracker's points then count for the file.
  - Tests: `the_release_that_is_the_held_file_never_replaces_it`, `a_video_one_byte_longer_than_the_held_file_is_another_file`, `a_release_past_the_size_or_against_the_facts_cannot_be_the_held_file`, `the_same_release_on_a_preferred_tracker_does_not_replace`, `a_release_packed_another_way_on_another_tracker_is_the_same_file`, `a_stored_release_name_tells_the_same_file_when_no_list_can`, `another_release_on_a_preferred_tracker_still_replaces`, `a_tracker_preference_alone_never_replaces_an_adopted_file`, `a_pack_is_the_held_files_when_its_list_holds_each_of_them` (`crates/bowerbird-engine/src/decide.rs`); `an_adopted_file_as_long_as_the_torrents_film_is_that_release_after_one_read`, `a_season_pack_names_each_adopted_episode_it_holds`, `a_release_chosen_by_its_size_is_not_taken_for_the_files_its_torrent_holds`, `an_imported_files_release_in_archives_is_not_taken_again`, `a_waiting_choice_does_not_give_way_to_the_file_held` (`crates/bowerbird-engine/tests/same_file.rs`)
  - Code: `same_file::parts`, `Engine::read_file_lists`, `Engine::judged_by_list`, `Engine::recognize` (`bowerbird-engine/src/same_file.rs`); `media_file::recognize` (`bowerbird-library/src/media_file.rs`); table `release_file_list`

## 3. Finding releases

- **3.1** Bowerbird follows each tracker's feed of new releases, every 15 minutes unless you change that schedule (3.7). It remembers the newest release it saw, and reads back to that release at the next poll. A release dated in the future can stay at the top of a feed for days. It is read once, and is never the release remembered while the feed shows any other.

  It also reads a tracker's feed at once in these cases, unless the feed schedule is off:
  - the tracker is added or turned on, or its feed is
  - Bowerbird starts

  You can switch a tracker's feed off. Bowerbird then does not monitor that tracker. It asks it only in these searches:
  - one that you or an agent start: a search, Choose or a new profile
  - the first search for a film or episode you want, when you ask for it or when it comes out

  No other search asks it: not the search for what is missing (3.2), and not the search for another release after one from a feed is refused. So a tracker that reads Not answering reads so until the next search that asks it (7.4).

  A feed poll that fails starts no search. The next poll reads on from the newest release seen.

  A feed poll that fails counts no new releases and none wanted. Activity then shows only when the poll was tried, never the counts of the poll before.
  - Tests: `pages_back_to_the_cursor`; `releases_below_one_dated_ahead_are_read_and_only_new_pages_asked_for`, `a_feed_dated_ahead_throughout_is_still_read_back_to_what_was_seen` (`crates/bowerbird-engine/tests/feeds.rs`); `a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound`; `a_wanted_film_comes_from_the_feed_with_no_search`; `a_tracker_is_searched_when_asked_and_never_by_a_timer`, `a_feeds_release_refused_is_looked_for_where_feeds_are_on`, `a_flagged_film_never_searched_is_left_to_its_first_search` (`crates/bowerbird-engine/tests/feed_off.rs`); `a_staggered_search_held_back_waits_and_asks_only_its_tracker` (`crates/bowerbird-engine/tests/rate_wait.rs`); `a_new_trackers_feed_is_read_at_once` (`crates/bowerbird/src/adding_an_adapter.rs`)
  - Code: `feed::Read::page` (`bowerbird-engine/src/feed.rs`), `Schedules::new_feed_due` (`bowerbird-engine/src/schedules/schedule.rs`); `RUN_CAUSE_LABEL` (`ui/src/words.ts`); `Engine::poll_feed` (`bowerbird-engine/src/follow.rs`), `Feeds` (`ui/src/pages/Activity.tsx`)
- **3.2** A missing film or episode is searched for at once when it comes out, and when you ask for it. A search you ask for, in the web UI or through an agent, does not wait for a schedule. It waits only for the trackers' limits (3.38).

  An import and a scan start no search. No timer searches for what is missing either, except `search_again`, for a film or show marked so (5.47). After its first search, any other missing film or episode comes from a feed, or from a search you ask for.

  Two things start one search of everything missing, on that tracker alone:
  - You add a tracker whose feed is on, or turn its feed on for the first time. The search starts after the first good read of its feed. The first tracker, at setup, counts too. So does a tracker you removed and add again. One you only switch off and on does not, nor does a site that goes from Prowlarr and comes back (3.44).
  - A gap of at least 2 hours. A poll reads back to the newest release it saw last time, 20 pages at most. When it does not get that far, some releases may have been missed. The gap runs from the last good poll to the oldest release this poll read. When the tracker gives no dates, it runs to this poll. A tracker's gaps start this search at most once a day.

  This search asks only for what is missing. A season pack it finds can still replace files you hold, when it is better (2.3, 4.5). To search again for what you hold, use Organize Library (8.40).
  - It makes one search a minute: one for each film, and one for each season (3.4).
  - Each search is a Task in the queue (8.39). The Task says when it starts, and you can cancel it. A restart loses none.
  - What is no longer missing when its turn comes is not searched for.
  - Trackers added together share each search.

  After a gap of any length, the next poll reads on from the newest release. The feed in Activity reads Had more Releases than Bowerbird read until its next good poll.

  A restart starts no search.
  - Tests: `a_tracker_removed_and_added_again_starts_the_search_of_what_is_missing` (`crates/bowerbird/src/adding_an_adapter.rs`); `an_added_tracker_is_asked_once_a_season_a_minute_apart`, `a_film_no_longer_missing_at_its_turn_is_not_searched`, `trackers_added_together_share_each_search`, `a_gap_of_two_hours_searches_what_is_missing_at_most_once_a_day` (`crates/bowerbird-engine/tests/search_missing.rs`); `what_a_gap_missed_ends_at_the_oldest_release_read` (`crates/bowerbird-engine/src/feed.rs`); `an_import_asking_one_season_leaves_the_held_ones_in_the_library` (`crates/bowerbird-engine/tests/held_asks.rs`); `only_a_part_never_searched_or_asked_for_is_due` (`crates/bowerbird-engine/src/pacing.rs`); `a_poll_pages_back_to_its_cursor_and_a_gap_opens_past_the_bound` (`crates/bowerbird-engine/tests/feeds.rs`); `title_search_searches_a_held_episode_its_profile_wants_better_than`; `a_season_asked_for_is_searched_at_once_and_the_rest_waits` (`crates/bowerbird-engine/tests/asked_again.rs`); `a_film_goes_from_wanted_to_placed_across_a_restart` (`crates/bowerbird-engine/tests/flow.rs`)
  - Code: `Engine::search_title`, what `title_search` runs; `Engine::missing_searches` (`bowerbird-engine/src/engine.rs`); `queue_missing` (`bowerbird-engine/src/task.rs`); `TitleSearchTask` (`bowerbird-engine/src/task_handlers.rs`); `Engine::feed_read` (`bowerbird-engine/src/follow.rs`); `forget_feed` (`bowerbird-engine/src/feed.rs`)
- **3.3** Bowerbird takes better copies of files you have from the feeds. It searches for them only when you or an agent start that. One schedule does too: `search_again`, for a film or show marked so (5.47). Whether a copy is better is decided in 2.3.

  What a feed or a search finds is judged against every held file of an open or a done request, whether the file wants better (2.9) or not. Picked files (4.9) and Locked ones (2.10) are left out. While a gone file waits for your answer (8.4), a feed replaces no other file of that film or show, but a search you start still can.

  These start a search for better copies:
  - Switching the film's or show's profile searches at once (2.8).
  - Asking from the film's or show's page searches at once.
  - Unlocking a film or show searches at once (2.10).
  - A change of many films and shows in Organize Library, or a save on the Tuner, starts them unless you switch them off (8.40, 2.20).
  - Search in Organize Library searches the films and shows you picked (8.40).
  - You can start a search of the library from the Tuner (3.43).
  - Replace in Library Doctor searches the film or show. It takes another file for the one you marked, past Locked and the upgrade threshold (8.48).

  A feed may bring a better copy while another release downloads. When it holds everything the download does, Bowerbird cancels the download and takes the better copy, unless the download must finish first (5.47). The canceled release is not blocked.

  Bowerbird keeps any other copy a feed brings while a release downloads or is being placed. It ranks them with the job's other releases and keeps the best 20, so a new copy is not dropped for being new. Once the download is placed, the kept releases are judged against the placed file, even after a restart.
  - Tests: `the_points_decide_a_replacement_however_the_release_arrives` (`crates/bowerbird-engine/tests/choice_readers.rs`); `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `a_done_film_takes_a_higher_level_from_a_feed_and_is_never_searched`; `an_open_wants_file_off_target_is_never_searched_and_a_feed_replaces_it`; `no_timer_finds_a_held_episode_a_better_copy_and_an_ask_does`; `a_done_film_asked_by_hand_takes_only_a_higher_level`; `a_canceled_wants_file_wants_no_better_and_is_never_upgraded` (`crates/bowerbird-engine/tests/better_copies.rs`); `a_new_profile_wanting_a_higher_level_searches_a_held_file_at_once`; `title_search_searches_a_held_episode_its_profile_wants_better_than`; `a_feeds_better_release_while_placing_is_taken_after_placing`; `a_restart_between_placing_and_the_next_decide_keeps_the_feeds_better_release`; `a_placed_jobs_alternative_no_better_than_its_file_starts_nothing`; `a_feeds_better_release_is_kept_beside_a_full_list_of_alternatives` (`crates/bowerbird-engine/tests/choosing.rs`); `a_full_list_of_alternatives_keeps_the_best` (`crates/bowerbird-engine/src/job.rs`); `every_reader_counts_a_done_wants_files_that_want_better_alike` (`crates/bowerbird-engine/tests/readers_agree.rs`); `held_sdr_on_target_reads_done_and_is_not_searched`, `held_hdr_off_target_reads_off_target_and_takes_an_hdr_copy_nearer`, `an_hdr_copy_replaces_a_file_without_hdr_on_target` (`crates/bowerbird-engine/tests/choosing.rs`); `a_title_search_takes_a_copy_scoring_the_minimum_increase_more` (`crates/bowerbird-engine/tests/choosing.rs`) (`crates/bowerbird-engine/tests/profile_searches.rs`) (`crates/bowerbird/src/tuning_save.rs`)
  - Code: `replaceable`, `search_now`, `Engine::searching_titles`, `TitleSearchTask` (`bowerbird-engine/src/engine.rs`, `task_handlers.rs`); `Engine::tuning_work`, `opens_a_file`, `most_gained` (`bowerbird-engine/src/tuning.rs`); `tuning_save::joint_check` (`bowerbird/src/tuning_save.rs`); `want::available`, `want::available_done`, `want::available_of`, `feed_replaceable`, `CompiledProfile::upgrade`; `job::left_alternatives`, `Engine::judge_left_alternatives`, `JobRow::chosen`; `job::offer`
- **3.4** When more than one episode of a season is missing, Bowerbird searches for the season as one, so a season pack can be taken. This holds for every search: of what is missing (3.2), one you ask for and a new profile. The last two do the same for held episodes. Specials are searched one at a time.

  The episodes a season search leaves missing are not searched for one by one. They wait for a feed, or for a search you ask for.

  A search for one episode may find no release at all on a tracker. Bowerbird then asks that tracker once more, for the whole season, because the episode may be there only inside a pack. Such a pack is taken only when it is worth it, or already in the download client (4.5). For example, after `S02E05` it asks for `S02`. That costs one more call, on that tracker only. It is not made when:
  - the tracker answered a search for that season in the last 24 hours; the job's step then reads `season asked lately`. Choose, the Tuner and a Library search ask anyway.
  - the tracker answered with any release, or failed
  - the show is searched by air date, as anime or by a year season (3.35)

  What the season search finds is judged as any result is (4.4, 4.5).
  - Tests: `a_season_s_missing_episodes_are_one_search`; `a_season_s_held_episodes_are_one_search_apart_from_its_missing`; `ten_held_episodes_wanting_better_are_one_season_search_once_asked_for`; `episodes_a_season_search_leaves_wait_for_a_feed`; `a_want_leaving_nothing_out_takes_the_pack_the_season_search_finds`; `an_episode_search_that_needs_no_season_asks_once`; `a_season_a_tracker_answered_is_not_asked_again_within_a_day`
  - Code: `pacing::search_groups`, `Engine::missing_searches`, `search_now`, `search_query`, `Engine::gather`, `episode_matcher::match_files`, `decide::held`, `numberingBox`, `season_after`
- **3.6** A tracker is a site Bowerbird reads through a short script called an Adapter. One Adapter serves any number of trackers.

  Every Adapter runs under the same limits:
  - It reaches only the tracker's own address and the hosts the Adapter lists.
  - It never sees the tracker's keys or passwords. It can read your user name in the site's answers, so a release whose name holds the same word keeps its whole name. A magnet with that word in its name is kept too.
  - Bowerbird calls the site over https on its usual port. It uses plain http or another port only where the tracker's own address does. A secret has a stricter rule (9.7).
  - A release the Adapter describes wrongly is dropped and counted. So is one with a name over 1,000 characters, a link over 8,192 bytes, or a line break in its link.
  - A release dated in the future counts as published now. Its place in the feed is not checked.
  - A link to a release's page is left out if it goes to a host the Adapter does not list.
  - A web page that makes more than 200,000 elements is refused.
  - An error message is cut to 300 characters, and a release's category to 200. A site's own id for a release is left out if it is over 8,192 bytes.
  - A regular expression over 4,096 bytes is refused.
  - A sign-in keeps at most 50 cookies, 8,000 bytes together. The cookie that proves the sign-in always has room.
  - Every request names Bowerbird and its version: `bowerbird/<version> (+https://github.com/delicatematter/bowerbird)`.

  Setup adds six Adapters: Torznab, UNIT3D, NexusPHP, Arcadia, RSS Feed and RSS Feed with Search. From then on they are yours, like one your agent adds. You can edit and remove them.
  - An Adapter you already have under the same id stays as it is.
  - One you removed does not come back by itself. Add Adapter, on the Adapters headline, lists it.
  - When a later version of Bowerbird ships a new Adapter, the next start adds it once.
  - An Arcadia site may list a torrent without a release name. A film's name is then put together from the title, year, edition, languages, video, audio, source and group the site gives. A film with no year, resolution or known source is left out, and so is a show, since the site does not say which episode it is.
  - When a later version ships a changed one, yours stays as it is. Restore Default on the Adapter's page fills in what Bowerbird ships, and Save keeps it. The button shows only while the two differ. `adapter_list` says so too.

  You or an agent can add an Adapter for a site Bowerbird does not know, with no new version of Bowerbird. You open, edit, check and save it on its own page. An agent reads `adapter_contract`: the guide with the contract, or one Adapter's source, fixtures, problems and trackers. Before there is an Adapter, an agent can look at one page of the site at a time, under the same limits. Agent Instructions, beside the Adapters headline, shows the same guide and contract to copy.

  Settings > Trackers lists every Adapter under its Adapters headline. A row names the trackers that use the Adapter, on or off, and a check that fails (3.31). No row says that a check passes, and there is no Check column while none fails. The row of an Adapter that a person or an agent saved also says who and when. Only an Adapter that no tracker uses can be removed. When a save adds a host to an Adapter, the save names the host, and Activity shows it with who saved.
  - Tests: `a_user_name_inside_a_release_name_leaves_the_name_whole`, `a_user_name_in_a_magnets_name_or_hash_keeps_the_release`, `a_feed_page_with_a_date_ahead_of_now_is_still_read` (`crates/bowerbird-indexers/tests/script_protocol.rs`), `the_user_name_a_script_reads_is_not_kept` (`crates/bowerbird-indexers/src/recent_responses.rs`), `a_relative_time_counts_back_from_the_answer` (`crates/bowerbird-indexers/src/host_functions.rs`), `hosts_hold_the_scheme_and_port`, `a_link_or_name_past_its_limits_is_dropped`, `a_date_ahead_of_now_is_now_and_an_info_url_off_the_hosts_is_left_out`, `a_page_of_too_many_elements_is_refused`, `an_adapters_error_text_is_cut`, `a_category_is_cut_and_a_site_id_past_its_limit_left_out`, `a_regex_past_its_length_is_refused`, `a_text_past_the_size_limit_is_refused_before_it_is_made`, `an_address_past_the_size_limit_is_refused_before_it_is_made`, `a_host_function_stops_once_the_time_is_over`, `a_full_jar_takes_no_more_but_the_session_cookie`, `a_header_the_connection_sets_is_refused`, `a_magnet_with_a_line_break_is_never_sent`; `the_page_adds_a_working_tracker` (`crates/bowerbird/src/adding_an_adapter.rs`, every block of [adapters.md](docs/adapters.md)); no answer: (`crates/bowerbird-indexers/tests/example_token.rs`) (`crates/bowerbird-indexers/tests/example_form.rs`) (`crates/bowerbird-indexers/tests/proxy.rs`), `a_timeout_and_a_refused_connection_are_no_answer` (`crates/bowerbird-indexers/src/script_protocol.rs`) (`crates/bowerbird-indexers/src/sign_in.rs`); `a_search_cut_mid_body_is_a_failed_call` (`crates/bowerbird-indexers/tests/example_token.rs`); `an_unsaved_adapter_yields_every_shipped_fixture`, `an_unsaved_adapter_stops_at_the_operation_limit`, `a_login_request_that_would_not_be_sent_is_an_error`; `an_unsaved_indexer_sends_one_page_under_its_rate_limit`, `an_unsaved_indexer_calls_a_saved_indexers_quota`, `an_unsaved_adapter_whose_hosts_omit_the_site_fails_before_sending`, `an_unsaved_indexer_is_sent_only_the_values_given_with_it`; `an_unsaved_indexers_feed_page_comes_back`; `a_look_needs_no_adapter_and_never_leaves_the_site`, `a_look_with_an_adapter_is_signed_in_and_fills_a_marker`, `a_look_counts_against_the_quota`, `a_held_answer_is_read_one_at_a_time_and_in_parts`; `the_contract_names_every_host_function`, `the_contract_schemas_are_the_types`; `the_contract_only_grows`, `removed_and_retyped_are_lost_added_is_gained`; `a_script_error_is_failing`, `a_site_down_is_not_failing`; `an_adapter_names_its_saver_and_one_placed_at_setup_has_none`; `an_agent_adds_a_tracker_through_mcp_and_a_want_is_searched_on_it`; `every_request_names_bowerbird_and_its_version` (`crates/bowerbird-indexers/tests/example_token.rs`); `a_save_that_adds_a_host_names_it_and_activity_shows_it`; `an_adapters_source_comes_without_the_guide_and_the_contract`, `adapter_list_names_the_trackers_that_use_each` (`crates/bowerbird/src/settings_save.rs`); `a_used_adapter_cannot_be_removed`
  - Code: `adapter_contract` (`bowerbird-indexers/src/adapter_contract.rs`); `adapter_check`, `Indexers::check_save` and `run_recorded` (`adapter_check.rs`, `recorded.rs`); `indexer_test`, `Indexers::unsaved`; `script_failure`; `adapter_list`'s `used_by`, `check` and `differs_from_shipped`; `hostsAdded` (`ui/src/pages/Activity.tsx`)
- **3.7** The Schedules page lists what runs on a schedule: following feeds, the search for what had to wait (5.47), the check for stuck downloads (5.2), library scans, running the automations on what you hold (5.54), looking up films and shows again, pruning old history, watch sync, the certificate, Prowlarr's trackers and lists (1.44).

  Two schedules start no sooner than an hour after Bowerbird starts: the check for stuck downloads and `search_again` (5.47). By then the download client has had time to go on, and the scan at the start has had time to look at each media path that was not loaded (8.4). Every other schedule that came due while Bowerbird was down runs at once. The time since the last run counts through a restart.

  You can switch a schedule off with Enabled, or give it any length from one minute to 365 days (`15m`, `6h`, `1d`). You change both in its row, and Save keeps the change with no restart. A wrong length is refused when you leave its box or save. Zero or less reads At least 1m, and over a year reads At most 365d.

  Four schedules cannot be switched here, because each follows a setting. Their tick shows whether they are on and takes no click. Only their length can be changed:
  - The certificate schedule is on exactly while Let's Encrypt is set up (9.42).
  - The watch sync schedule is on exactly while a Jellyfin or a Plex has Sync watch data on (8.44).
  - The Prowlarr schedule is on exactly while a Prowlarr is connected (3.44).
  - The list schedule is on exactly while a list is on (1.43).

  `schedule_set` refuses to switch these four, and says what the schedule follows. Turning the setting on starts the schedule from then. An on or off that an older build stored for them decides nothing.

  The metadata refresh is fixed: it is always on and runs every hour (6.3). Enabled reads Always, and its length is text, so the row has nothing to change. `schedule_set` refuses to change either, and `schedule_list` gives it as `fixed`. What an older build stored for it decides nothing.

  Run now starts a run at once, even when the schedule is off, and shows the result when the run ends. Pressed again during a run, it starts nothing. The next run is then a full length away, unless this one waits.

  Run now only starts the run early. The run does what a run on time would do at that moment, and skips no wait. In the first hour after Bowerbird starts, a run of the check for stuck downloads cancels nothing and a run of `search_again` queues nothing, and Last run says Waiting until and when the hour ends. After a failed request, a run of the certificate schedule asks for nothing until its wait is over (9.44), and Last run says the same with that time. The next run is at that time, even when the schedule is off. Until then, changing Enabled or the length does not move that run, and turning the schedule off, here or by the setting it follows, does not stop it. A new length counts from that run. After a restart the run is still at that time, or at once when that time has passed. If the hour after the restart is not over by then, it does nothing, and Last run says the new time.

  When Run now fails, the whole error stands in place of Last run until the next run.

  Last run is empty until the first run, and Next run is empty while the schedule is off, unless a run waits until a time. The last run says what is true now:
  - A newer scan, such as one started from the Library, shows in place of the library scan's own run, with how many media paths it scanned.
  - A feed run with no feed to read shows only its time. Under the run, each feed that fails or waits is named, with its error or the time it goes on.
  - A check for stuck downloads that reached no download client says Not answering, or No download client when there is none.
  - The metadata refresh says how many films and shows the run queued for a look-up, with or without a file, removed films included. One whose look-up waits already is not counted, whether for its turn or after a failed one. It leaves no line in Activity unless it fails.

  The schedule that deletes old Events and finished jobs is named `pruning`. A length stored under its older name, `retention`, is not read, so `pruning` starts at its default of every day. The schedule that looks films and shows up again is named `metadata_refresh`. What was set under its older name, `title_refresh`, is not read.
  - Tests: `an_off_schedule_never_runs_but_run_now_still_does`; `run_now_answers_at_once_and_its_end_is_read_later`; `retiming_moves_the_next_run_and_it_runs_at_its_new_time`; `reads_a_span_or_the_every_and_unit_older_builds_wrote`; `less_than_a_minute_is_refused`; `more_than_a_year_is_refused`; `run_now_does_the_work_each_schedule_names`, `stuck_downloads_and_search_again_wait_out_the_first_hour_however_started` (`crates/bowerbird/src/schedule_work.rs`); `a_run_that_waits_until_a_time_runs_then`; `a_schedule_that_waits_at_launch_starts_an_hour_after_it_at_the_soonest`; `a_schedule_that_does_not_wait_runs_at_a_launch_only_when_due`; `ui/scripts/schedule-every.test.ts` (`crates/bowerbird-engine/tests/schedules.rs`); `a_fixed_schedule_takes_no_change_and_reads_none_stored`, `certificate_and_watch_sync_are_on_exactly_while_their_feature_is`, `schedule_set_refuses_to_switch_a_followed_schedule_either_way`, `a_stored_retention_row_is_left_alone_and_pruning_runs_at_its_default` (`crates/bowerbird-engine/tests/schedules.rs`)
  - Code: `metadata_refresh` (`crates/bowerbird/src/schedule_work.rs`); `LastScan` (`ui/src/pages/Schedules.tsx`); `ScheduleDefault::follows`, `ScheduleDefault::fixed`, `Schedules::records`, `Schedules::set` (`crates/bowerbird-engine/src/schedules`); `follows` (`crates/bowerbird/src/schedule_work.rs`); `Row` (`ui/src/pages/Schedules.tsx`)
- **3.8** To add a tracker, you pick an Adapter on the settings page. Then you give the site's name, its address, and what the Adapter asks for. That can be a key, a password, or a value such as the name of a header. An Adapter made for one site fills in the address. The name starts empty and must be given, by an agent too. A tracker saved without one by an older version goes by its Adapter's name. A new tracker is switched on, and its page has the switch (3.10). The page then says Added and the site's name.

  Each value the Adapter asks for has its own row, with the Adapter's label. A missing or wrong value is refused at its field. Every other row shows its setting key after `tracker.`. In the settings:
  - Keys and passwords are settings of the tracker, such as `tracker.api_key` or `tracker.username`. Each is stored as a secret.
  - Other values are under `tracker.variables`, such as `tracker.variables.key_header`.
  - An Adapter cannot name a value with a key every tracker has, such as `rate_limit`.
  - Only a value the Adapter does not ask for has a remove button.

  No page asks for what the site can say by itself. A Torznab site says which ids it finds a film and a show by: IMDb, TMDB or TVDB. Bowerbird asks it before a search, and keeps the answer for a day or until it restarts. Until the site says, it is searched the way the tracker was set up before, else by name.

  On a tracker's page you can switch it to any Adapter. Each choice names the Adapter. A switch does this:
  - The page shows what the new Adapter asks for, with new values empty. The save waits until every needed one is given.
  - Values the new Adapter does not ask for are removed.
  - The tracker's session ends, so the next call signs in once (3.17).
  - Bowerbird forgets the values the site put in its links.
  - A password on hold stays on hold when the keys stay the same (3.22).

  New code in the same Adapter keeps the session.
  - Tests: `a_shipped_adapter_is_placed_once_then_edited_removed_and_put_back`, `an_adapter_already_under_a_shipped_id_is_left_alone` (`crates/bowerbird/src/settings_save.rs`); `every_shipped_adapter_yields_its_fixtures_listings`; `a_header_refuses_a_variable_no_tracker_could_fill`, `a_tracker_gives_what_its_adapter_needs_and_nothing_else`, `a_script_gets_plain_values_defaults_markers_and_nothing_for_an_unset_one` (`crates/bowerbird-indexers/src/variable.rs`); `a_header_named_by_a_variable_carries_the_keys_marker`, `torznab_asks_by_what_the_site_said_it_knows`, `a_torznab_key_goes_in_the_address_or_the_header_named`, `unit3d_asks_by_id_in_the_categories_given`, `nexusphp_asks_by_name_with_the_tag_or_year_first`, `arcadia_asks_by_name_alone_with_the_key_in_its_header`, `an_arcadia_feed_keeps_an_old_torrent_for_its_own_page` (`crates/bowerbird-indexers/tests/fixtures.rs`); `an_rss_feed_keeps_its_key_and_drops_only_its_bad_items`, `an_rss_feed_with_search_asks_by_name_with_the_year_or_tag` (`crates/bowerbird-indexers/tests/rss.rs`); `a_torznab_site_is_searched_by_what_it_says_it_finds_by`, `a_site_that_does_not_say_what_it_finds_by_is_still_searched` (`crates/bowerbird-indexers/tests/script_protocol.rs`); `a_new_tracker_needs_a_name_and_an_old_one_without_stays` (`crates/bowerbird-indexers/src/tracker.rs`); `two_trackers_share_an_adapter_each_with_its_own_name_and_values` (`crates/bowerbird/src/settings_save.rs`); `a_sign_in_that_sets_pass_reads_the_feed`; `ui/scripts/tracker-add.test.ts`; `switching_a_trackers_adapter_signs_in_once_at_the_next_poll`, `a_switch_keeps_the_sign_in_hold`, `changing_an_adapters_code_keeps_the_session`, `values_are_forgotten_once_the_tracker_switches_adapter`; `a_key_the_schema_leaves_open_reads_as_its_other_field` (`crates/bowerbird-settings/src/field.rs`); `the_header_calls_for_its_functions` (`crates/bowerbird-indexers/src/adapter.rs`)
  - Waits on #14: a local run, by hand
  - Code: `place_once` (`bowerbird-settings/src/config/items.rs`); `SHIPPED` (`bowerbird-indexers/src/adapter.rs`); `offeredAdapters`, `newTracker`, `switchedAdapter` (`ui/src/tracker-add.ts`); `trackerState` (`ui/src/words.ts`) reads one missing from `tracker_list` as Not checked; `SiteSessions::settle` (`bowerbird-indexers/src/sign_in.rs`), `LinkAccess` (`link_access.rs`); `variableRows` (`ui/src/tracker-add.ts`), `Unread` (`ui/src/pages/TrackerPage.tsx`), `field_of` (`bowerbird-settings/src/field.rs`), `OWN_KEYS` (`bowerbird-indexers/src/tracker.rs`)
- **3.9** While a request is open, Bowerbird keeps each release that a feed brought for its film or show and that was turned down. It keeps such a release for 14 days, and at most 200 for each film or show. The keys in its links stay hidden. The Shadow comparison reads these releases.
  - Tests: `a_wanted_film_comes_from_the_feed_with_no_search`; `a_title_keeps_its_newest_up_to_the_cap`; `feed_rejects_go_after_14_days_even_when_history_is_kept_forever`; `every_kept_feed_reject_decodes`
  - Code: `feed_reject` (`bowerbird-core/src/store/feed_reject.rs`), `Engine::keep_rejects` (`bowerbird-engine/src/follow.rs`)
- **3.10** You can switch a tracker off with Enabled on its row, or `tracker.enabled` on its page. Bowerbird then never calls it: no search, no feed and no sign-in. Its settings and keys stay, so you type nothing to switch it on again.

  A release the tracker listed before is never taken while the tracker is off. This holds for a release that:
  - a feed brought
  - a job collected
  - is kept to replace a download the profile rules out
  - is on the list you pick from

  Such a release is left out, not refused. Once the tracker is on again, the release can be taken.
  - Tests: `a_tracker_switched_off_is_never_called_and_on_again_is`; `an_apply_reaches_the_next_search`; `a_call_that_never_connects_spends_no_quota`; `ui/scripts/words.test.ts`; `a_release_collected_before_its_tracker_was_switched_waits_until_it_is_back`, `a_kept_alternative_replaces_a_ruled_out_download_only_while_its_tracker_is_on`, `a_pick_from_the_kept_list_waits_for_its_tracker_to_be_on`, `a_tracker_switched_off_while_an_add_is_held_back_refuses_nothing` (`crates/bowerbird-engine/tests/hunt_trackers.rs`)
  - Code: `Indexers::build` (`bowerbird-indexers/src/indexers.rs`), `RateLimiter::refund` (`bowerbird-http/src/rate_limiter.rs`), `OnTick` (`ui/src/pages/Trackers.tsx`); `decide::used`, `decide::decide` (`bowerbird-engine/src/decide.rs`); `Engine::fetch` (`bowerbird-engine/src/engine.rs`)
- **3.11** A tracker can name a proxy, as `http://host:port`, on its page. Every call Bowerbird makes for that tracker then goes through the proxy: sign-in, feed, search and the torrent file. Every other tracker and service is called directly. Bowerbird never reads the proxy environment variables, such as `HTTPS_PROXY`.

  To an https site, the encryption runs end to end through the proxy.

  When the proxy is down or refuses the site, the tracker reads Not answering, and the reason names the proxy. That costs no sign-in and no daily call.

  A save refuses a proxy address with a user or password, with another scheme, or with no port.
  - Tests: `a_tracker_with_a_proxy_signs_in_polls_searches_and_fetches_through_it`, `a_proxy_that_is_down_reads_as_not_answering_and_costs_no_sign_in`, `a_proxy_that_refuses_the_host_reads_as_not_answering_and_costs_no_sign_in` (`crates/bowerbird-indexers/tests/proxy.rs`); `no_client_reads_the_proxy_environment`, `an_https_request_tunnels_to_its_host_and_tls_runs_inside`, `a_proxy_down_or_refusing_is_named_and_spends_nothing`, `a_proxied_client_shares_the_rate_limits`; `a_bad_proxy_is_refused_at_save_by_its_field`, `a_proxy_is_http_a_host_and_a_port_and_nothing_else`, `a_tracker_saved_before_proxy_reads_with_none`; `every_tracker_field_has_one_section_on_its_page`
  - Code: `Tracker::proxy`, `Indexers::built_with`; `HttpClient::through`, `client_builder` (`bowerbird-http/src/http_client.rs`); `url_field::check_proxy`
- **3.12** A feed may bring a release for a season or episode that the show does not list yet. If the request would take that episode once listed, Bowerbird looks the show up again at once. It then judges the release against the new list.
  - This look-up asks the metadata service itself, not a saved answer.
  - Bowerbird does this at most once an hour for each show, also through a restart.
  - If the show still does not list the episode, Bowerbird keeps the release as turned down (3.9). It marks the release as naming an episode the source did not list.

  The Compare page shows such a release as ruled out for that reason. The reason stays, even if the source lists the episode later.
  - Tests: `a_name_is_not_listed_when_the_scope_would_take_what_the_title_lacks`; `a_get_past_the_cache_asks_again_and_caches_the_answer`; `a_grab_a_feed_kept_as_not_listed_reads_ruled_out_for_that_reason` (`crates/bowerbird-compare/tests/compare_list.rs`); `a_feed_release_not_listed_yet_looks_the_show_up_hourly_until_it_is_and_is_chosen` (`crates/bowerbird-engine/tests/unlisted_episodes.rs`)
  - Code: `Engine::refresh_not_listed`, `names_not_listed` (`bowerbird-engine/src/follow.rs`); `past_the_cache` (`bowerbird-core/src/plugin/metadata_source.rs`), `MetadataClient::body`; `Engine::refresh_past_the_cache`; `FeedReject::not_listed` (`bowerbird-core/src/store/feed_reject.rs`); `Group::row` (`bowerbird-compare/src/compare_list.rs`)
- **3.17** Some sites need a sign-in. Bowerbird posts the site's sign-in form with your user name and password, and keeps the session cookie the site sends back.

  The session is kept in memory only and is never stored, not even encrypted. So Bowerbird signs in again after every restart, when a call first needs the site. For a tracker with a feed, that is the feed read at start (3.1). Calls that wait for the same sign-in share it, so ten waiting calls sign in once.

  A site that asks for a CAPTCHA at every sign-in needs no form. You sign in with your own browser and paste its cookie into the tracker's page, where the Adapter asks for it. Bowerbird sends that cookie with every call to the site, the torrent file's too. When it expires, the tracker reads Unauthorized (3.26) and raises a Warning (7.4) until you paste a new one.

  A session ends in these cases:
  - The site no longer accepts it. Bowerbird drops it and signs in once.
  - You change the user name or password. The day's count of sign-ins made with the old ones goes too (3.22).
  - You switch the tracker to another Adapter (3.8).
  - The tracker is removed. Its stored count of sign-ins goes too, at the save or at the next start.

  A tracker whose settings file is there but does not load keeps its session. Once the file is fixed, the tracker works with no new sign-in.
  - Tests: `a_cookie_a_person_pastes_reads_a_site_until_it_expires` (`crates/bowerbird/src/adding_an_adapter.rs`); `a_restart_signs_in_once_at_first_need_however_many_wait` (`crates/bowerbird-indexers/tests/site_session.rs`); `a_session_the_site_ended_costs_one_sign_in`; `a_session_made_with_another_password_is_dropped`; `a_tracker_left_out_of_config_loses_its_days_sign_ins`, `a_tracker_deleted_by_a_save_loses_its_session`; `a_tracker_file_that_fails_to_load_keeps_its_session` (`crates/bowerbird-indexers/tests/site_session.rs`); `ids_on_disk_counts_a_file_that_fails_to_load`
  - Code: `SiteSessions::settle`, `SiteSessions::of` (`bowerbird-indexers/src/sign_in.rs`); `AdapterIndexer::session_ended` (`bowerbird-indexers/src/script_protocol.rs`); `SiteSessions::settle` (`bowerbird-indexers/src/sign_in.rs`), `days_sign_ins::associated` (`bowerbird-indexers/src/days_sign_ins.rs`); `DaysSignIns::seal` (`bowerbird-indexers/src/days_sign_ins.rs`); `SiteSessions::forget_all_but`, `follow_config` (`bowerbird-indexers/src/indexers.rs`), `Config::ids_on_disk`; `follow_config`, `TrackersOnDisk` (`bowerbird-indexers/src/indexers.rs`), `Config::ids_on_disk` (`bowerbird-settings/src/config/items.rs`)
- **3.22** Sites lock accounts that sign in too often, so Bowerbird limits its sign-ins.

  Bowerbird signs in to a tracker at most three times a UTC day. The first sign-in after each start is free, so restarts alone never lock a tracker out. A restart does not reset the count. Once the three are spent, the tracker reads `signed out: today's 3 sign-ins are spent`. That lasts until 00:00 UTC, or until you change its user name or password. Meanwhile a start signs in nothing either. Such a change resets the count but gives no second free sign-in. So one run with one change can sign in seven times: 1, then 3, then 3.

  Bowerbird holds a password when the site does one of these:
  - refuses the sign-in
  - answers the sent password with a page that is no sign-in
  - asks for a second factor or a CAPTCHA, which Bowerbird never answers
  - does not set the cookie the Adapter names as proof of a sign-in, such as `pass`

  A held password is not tried again, even after a restart, until you change it or clear the hold.

  A sign-in with no answer is not held and does not count, not even as the free one. That is a dropped connection, a TLS, proxy or timeout failure, or an answer cut off in its body. A redirect counts as an answer by its status and headers alone. The next feed poll or search tries again, at most four times an hour. Meanwhile the tracker reads Not answering (7.4). A sign-in cut off because Bowerbird itself stops is no failure.

  A hold that an older build stored for a sign-in with no answer is lifted at start.
  - Tests: `a_restart_keeps_the_days_sign_ins`, `three_counted_sign_ins_hold`, `a_hold_stands_across_a_start`, `the_count_survives_a_start` (`crates/bowerbird-indexers/tests/site_session.rs`); `sign_ins_are_counted_per_day`, `a_sign_in_that_never_reached_the_site_is_given_back` (`crates/bowerbird-indexers/src/sign_in.rs`); `a_starts_sign_in_is_free` (`crates/bowerbird-indexers/tests/site_session.rs`); `a_starts_sign_in_that_never_reached_the_site_is_given_back` (`crates/bowerbird-indexers/src/sign_in.rs`); `the_pages_login_throws_challenge_on_a_captcha`; `a_sign_in_cut_off_through_its_proxy_sets_no_hold_and_the_next_poll_signs_in`; `a_post_the_connection_drops_on_sets_no_hold_and_the_next_poll_signs_in`; `a_sign_in_cut_off_by_our_own_stop_records_nothing`; `a_post_sent_back_to_the_form_is_held_and_never_posted_again`; `a_captcha_answering_the_post_is_held_and_never_posted_again`; `an_unreadable_landing_page_is_spent_and_never_posted_again`; `a_post_the_connection_drops_on_is_posted_again_at_the_next_search`; `a_proxy_that_refuses_is_tried_four_times_an_hour`; `unanswered_sign_ins_are_capped_per_hour`; `a_hold_stored_as_unanswered_is_lifted_at_start`; `a_sign_in_after_a_restart_cut_mid_body_sets_no_hold_and_the_next_poll_signs_in`; `a_sign_in_redirect_whose_body_is_cut_signs_in`; `a_sign_in_that_sets_no_pass_is_held_and_never_posted_again`; `a_sign_in_that_sets_no_pass_cookie_is_held_and_never_posted_again`
  - Code: `SiteSessions::count_sign_in`, `SiteSessions::settle` (`bowerbird-indexers/src/sign_in.rs`), `DaysSignIns.sign_ins` (`bowerbird-indexers/src/days_sign_ins.rs`); `SiteSessions::count_sign_in`, `SignInKind`, `SiteSession.start_signed_in` (`bowerbird-indexers/src/sign_in.rs`)
- **3.23** Bowerbird asks for a film by its IMDb or TMDB id where the tracker takes one. If no release found is of that film, Bowerbird asks that tracker once more, by name and year. That finds the film on a tracker whose rows carry no such id. It costs one more call, on that tracker only. It is not made where the Adapter does not say what words it sends, or would send the same words again. A show is not asked for again by name. The usual title match judges what either search brings.

  A tracker searched by words is asked for one episode by the show's name and `SxxEyy`.

  A name is sent the way release names spell it, because many trackers match only that:
  - An apostrophe is dropped: `What's` is sent as `Whats`.
  - An accent is dropped: `Amélie` is sent as `Amelie`.
  - `&` is sent as `and`.
  - A hyphen inside a word stays, as in `9-1-1`.
  - Any other mark between words becomes one space.
  - A name made only of marks is sent as written.

  For example, `Nora Quill: What's in a Lantern?` is sent as `Nora Quill Whats in a Lantern`.

  A search says what it came to at each tracker, one row for each, the same in the request's Last search row, the job's steps in Activity and Compare, and a film's or show's search in the Tuner. The row gives:
  - A check and the releases its queries brought together, or a cross and why it failed. A tracker failed when it answered none of its queries.
  - What it was asked, in the words sent. With more than one query, each has its own count or failure: `imdbid=tt0000042` · 0 Releases. So you can tell a site that has nothing from a query the site does not understand.

  Choose shows the check or the cross alone (1.13).

  The reason a search failed is one of these, and agents get its code:
  - Unauthorized: the site refused the key or the sign-in.
  - Not answering: the site gave no answer.
  - Paused: the tracker's limits, or a pause the site asked for, hold the search back.
  - Quota spent: its daily quota is used up.
  - Answer not understood: the site answered, and the Adapter could not read it.
  - Failed: anything else, or a search an older Bowerbird stored with no reason.
  - Tests: `a_failed_search_gives_one_reason` (`crates/bowerbird-engine/src/engine.rs`); `ui/scripts/tracker-answers.test.ts`; `nothing_on_offer_says_what_each_tracker_was_asked`; `the_search_terms_are_the_words_sent`; `an_episode_is_asked_by_its_shows_name_and_tag` (`crates/bowerbird-indexers/tests/fixtures.rs`); `a_film_not_found_by_id_is_found_by_name`, `a_tracker_with_nothing_more_to_ask_is_asked_once` (`crates/bowerbird-engine/tests/name_after_id.rs`); `a_film_with_punctuation_is_found_by_its_release_spelling`, `a_show_is_asked_by_its_release_spelling` (`crates/bowerbird-engine/tests/name_search_words.rs`); `a_name_is_sent_as_release_names_spell_it` (`crates/bowerbird-upstream/src/metadata_types/title.rs`); `each_search_says_what_it_asked_and_a_list_asks_for_what_it_is_for` (`crates/bowerbird-engine/tests/pick_scope.rs`)
  - Code: `IndexerProtocol::search_terms`, `SiteRequest::terms`, `Missed::write_words`, `engine::asked_terms`; `engine::search_failure`, `queries_after`, `Engine::gather` (`bowerbird-engine/src/engine.rs`); `TrackerAnswers` (`ui/src/tracker-answers-table.tsx`), `trackerAnswers` (`ui/src/tracker-answers.ts`), `SEARCH_FAILURE_WORDS` (`ui/src/words.ts`); `release_spelling` (`bowerbird-upstream/src/metadata_types/title.rs`), `search_query` (`bowerbird-engine/src/engine.rs`)
- **3.25** A tracker's page has a Connect button. Connect tests the tracker with the values on the page, saved or not. It reads the first page of the tracker's feed once, under the rate limit and daily quota of the saved tracker. It saves nothing, and a key you typed is used for that test alone. Only Save saves. It runs only when you click it, and opening the page calls no tracker. A check then stands beside it, or a cross with the reason. An edit clears it, and a save of the tested values does not. A value that a save would refuse is refused at its field, and nothing is called.

  When it works with no unsaved changes on the page, it counts as a feed check that worked. The tracker stops reading Failing at once, and its Warning closes. With unsaved changes it says nothing of the saved tracker. When it fails, it records no failure.

  Connect is off for a tracker that is switched off, and for one with no changes that Bowerbird does not call: Invalid, Paused, Sign-in stopped, or missing its key (3.26).
  - Waits on #14: a local run, by hand
  - Code: `ConnectButton` (`ui/src/connect-button.tsx`), `trackerAsked` (`ui/src/pages/TrackerPage.tsx`), `indexer_test`, `Engine::tracker_worked_of`
  - Tests: `a_passed_test_of_a_saved_tracker_clears_its_polls_failure`, `a_test_of_a_trackers_typed_values_stores_nothing` (`crates/bowerbird/src/prowlarr.rs`)
- **3.26** A tracker has one state, the same on Settings > Trackers and on its own page. The state shows as a word only when it stops the tracker: nothing stands there for Working, Not called and Off, and the list has no State column while no tracker has a word to show. In setup, which has no switch for a tracker, Off shows too. Where a tracker has a Connect, on its own page and in setup, a check beside that stands for Working, and a cross with the reason for Unauthorized, Failing, Not answering and a missing key. The state is the first of these that is true:
  - Invalid: its settings file has an error.
  - Not checked, with the reason in words: a key it needs is missing. Bowerbird starts without the tracker.
  - Off: you switched it off (3.10).
  - Sign-in stopped: its password is on hold (3.22).
  - Unauthorized: the site turned its key down.
  - Paused: its limits, or a pause the site asked for, stop every call for now (3.38).
  - Failing: its feed shows a problem that needs you (7.4).
  - Not answering: its feed checks and searches get no answer (7.4).
  - Working: a sign-in, a feed read, a search or a download link has worked.
  - Not called: nothing has worked yet.

  While a tracker's last feed check failed, its feed in Activity shows the same word.

  A restart keeps a tracker Working, and removing the tracker clears that. A list that is already open changes its word when a feed poll signs in or has its key answered.

  With nothing set under `tracker.search_for`, it shows the kinds the tracker is searched for, never None. The Feed column is empty until the tracker's feed is first read, and so is Last read under Feeds in Activity. A tracker whose Adapter has no search, such as RSS Feed, is read for its newest releases alone, films and shows. Its page says Not searched in place of the number of pages a search reads. Settings > Trackers with no tracker reads No Trackers.
  - Tests: `ui/scripts/words.test.ts`; `a_tracker_with_no_feed_reads_worked_from_its_search_until_removed` (`crates/bowerbird-engine/tests/unanswered.rs`); `an_indexer_without_its_secret_is_off_and_with_it_ready`; `tracker_list_says_a_key_works_or_is_refused`; `tracker_list_says_signed_in_refused_and_paused`
  - Waits on #14: a local run, by hand
  - Code: `useTrackerList` (`ui/src/tracker-names.tsx`), `StateWord` (`ui/src/pages/Trackers.tsx`); `trackerState` (`ui/src/words.ts`); `feed::worked` (`bowerbird-engine/src/feed.rs`); `kinds_used_for` (`bowerbird-indexers/src/tracker.rs`); `RuleRows` (`ui/src/pages/TrackerPage.tsx`); `namesOf` (`ui/src/tracker-names.tsx`)
- **3.31** An Adapter keeps fixtures: answers from its site, each with what the Adapter should make of it. The Adapter's check runs the Adapter on its fixtures.

  An agent runs the check with `adapter_check`, also on answers it hands over. It can also ask for the request the Adapter would send for a feed page or a search. The check builds that request and says what is wrong with it. The check calls no site. Each problem says where it is and quotes the source line. A fixture's problem says what was expected and what came back, with the Adapter's own words for a failure. On the Adapter's page, a problem marks its source line.

  Every save of an Adapter runs the same check:
  - A problem in the header or the source refuses the save.
  - A failing fixture refuses the save while a tracker that is on uses the Adapter. Otherwise the Adapter is saved with its problems.
  - A save is also refused when it turns on a tracker whose Adapter fails its fixtures, or switches a tracker that is on to such an Adapter.

  A tracker's recent answer can be kept as a fixture of its Adapter. Its keys and your user name are replaced by markers, also a key the Adapter or the tracker named only after the answer came. A fixture is refused while it holds:
  - a cookie
  - 16 or more letters and digits in a row, with at least one of each, because that looks like a key

  A 40-digit hex info hash is allowed, and so is the value of a parameter the Adapter names as plain. The refusal says where the problem is and how long, never the value.

  Keeping the same fixture again under its name changes nothing. A changed Adapter keeps its fixtures, and removing an Adapter removes them. An Adapter from setup comes with fixtures, which are kept and removed like any other. The save that puts back the Adapter Bowerbird ships puts its fixtures back too. Another Adapter can take a copy of them.
  - Tests: `a_request_is_built_and_checked_and_none_is_sent` (`crates/bowerbird-indexers/tests/adapter_check.rs`), `a_key_declared_later_is_marked_in_what_is_held` (`crates/bowerbird-indexers/src/recent_responses.rs`); `a_kept_answer_with_a_key_shaped_run_is_refused_and_never_shows_it`, `a_recent_answer_kept_as_a_fixture_reads_back_with_markers_and_no_cookie`, `a_copy_takes_fixtures_from_another_adapter`, `a_shipped_adapters_fixtures_are_kept_and_removed_like_any_other` (`crates/bowerbird-indexers/tests/adapter_fixture.rs`); `every_shipped_fixture_passes_the_keep_scan_under_its_adapter`; `a_removed_adapter_takes_its_fixtures_and_one_saved_again_has_none` (`crates/bowerbird/src/settings_save.rs`); `an_adapter_s_own_error_comes_back_with_its_line`; `a_runtime_error_quotes_its_source_line`; `a_fixture_that_yields_too_few_says_expected_and_got`; `every_shipped_adapter_passes_its_own_check`; `a_failing_adapter_is_refused_over_one_an_on_tracker_uses_and_saved_when_unused`; `a_tracker_turned_on_or_switched_over_a_failing_adapter_is_refused`
  - Code: `adapter_fixture_keep`, `check_keys`, `delete_fixtures`, `place_fixtures` (`bowerbird-indexers/src/adapter_fixture.rs`); `Config::delete_with`, `Config::save_with` (`bowerbird-settings/src/config/items.rs`); `key_runs` (`bowerbird-http/src/key_scan.rs`)
- **3.35** Some shows are not searched by season and episode number.
  - Daily: a show tagged daily is searched one episode at a time, by air date. Bowerbird takes the release dated that day.
  - Anime, more than one episode: a show tagged anime is searched by its name alone, so a batch numbered across seasons can be taken.
  - Anime, one episode: it is searched by its absolute number. If no release found holds the episode, that tracker is asked once more by `SxxEyy`. A release named either way is taken.
  - Year season: a season numbered by a year, 1900 to 2099, is searched as one season, even for one episode. Its releases are named `S1933`, never `S1933E23`. A number another episode order gives the episode is still asked for (4.14). A pack of the season is taken as any season pack is.

  A tag comes before a year: a show tagged daily or anime keeps its own way of searching.

  When you ask for a show, the web UI has a switch for the daily tag and one for the anime tag. Each is on when the built-in rules give that tag (5.7), and you can turn it off.
  - Tests: `a_year_season_is_asked_as_the_season_only_and_an_ordinary_ones_single_episode_alone_too` (`crates/bowerbird-engine/tests/year_season.rs`); `a_season_is_asked_by_each_season_another_order_gives_it` (`crates/bowerbird-engine/tests/readings.rs`); `a_season_of_an_anime_is_one_search_by_name_and_each_file_is_placed_on_its_episode`; `one_episode_is_asked_for_as_sxxeyy_when_its_absolute_number_finds_none_of_it`; `title_create_tagged_anime_finds_several_missing_episodes_of_a_season`; `a_show_added_tagged_daily_takes_the_release_dated_each_air_date`; `metadata_lookup_shows_a_known_titles_stored_tags`; `ui/scripts/numbering-tag.test.ts`
  - Code: `by_year`, `search_query`, `queries_after` (`bowerbird-engine/src/engine.rs`)
- **3.37** A search asks all its trackers at once, and waits only at the trackers it asks. Each tracker takes one search at a time, and its turn goes round the films and shows waiting there.

  For example, one show has ten season searches at a tracker that allows one search a minute. Another film's search there waits one minute, not ten. Its searches at other trackers are answered at once.

  A release is chosen only once every tracker asked has answered or failed, or is held back by its limits (3.38). While a search waits, other searches, downloads and feed finds go on. Each tracker's rate limit and daily quota still hold. Choose does not wait in line.
  - Tests: `tinker_comets_seasons_at_a_paced_tracker_hold_no_other_titles_choice`, `the_paced_tracker_gets_one_search_a_minute_across_all_jobs`, `a_feed_poll_is_chosen_while_a_search_waits_at_a_paced_tracker` (`crates/bowerbird-engine/tests/tracker_lines.rs`); `the_turn_goes_round_the_titles_and_a_dropped_search_passes_it_on` (`crates/bowerbird-engine/src/tracker_line.rs`)
  - Code: `TrackerLines` (`bowerbird-engine/src/tracker_line.rs`); `Engine::search_apart`, `Asking::ask`, `Engine::search_on` (`bowerbird-engine/src/engine.rs`)
- **3.38** A tracker's limits can hold a search back. The limits are:
  - its daily quota is spent (3.39)
  - its next free call is over 5 minutes away
  - the site asked Bowerbird to slow down, with a 429 or a 503

  When every tracker for a film or show is held back, no search starts for it, not even one you ask for. A search you ask for and a profile change wait in the queue, and run by themselves once a tracker can be asked. The queued task reads Waiting, with the time it goes on. The request reads Waiting or Quota spent, with that time as its next search.

  When only some trackers are held back, the releases of the others are judged at once. Only the held trackers are asked later. What they bring starts a new choice, or joins the running download as another release to fall back on.

  Waiting is no failure and no warning. A search that started but could then ask no tracker ends canceled, with the reason and the time. It does not count as a search: the last search, the next search time and the failed searches stay as they were.

  A restart keeps every waiting search. A search made meanwhile answers for the waiting one. Time spent waiting for a tracker's turn does not count toward the hour a task has to finish.

  After a 429 or a 503, Bowerbird leaves the tracker alone for as long as the site says, or a minute if it does not say. Each refusal after that doubles the wait. No wait is over an hour. A good answer makes the wait short again.
  - Tests: `a_spent_quota_starts_no_search_and_the_want_reads_it_until_the_reset`, `a_job_that_meets_spent_quotas_ends_canceled_and_counts_as_no_search`, `one_spent_tracker_beside_one_that_answers_is_the_usual_search` (`crates/bowerbird-engine/tests/quota_spent.rs`); `a_spent_quota_says_when_it_resets` (`crates/bowerbird-indexers/tests/script_protocol.rs`); `ui/scripts/words.test.ts`; `the_queue_waits_for_a_held_tracker_and_goes_on`, `a_job_that_meets_a_pause_is_searched_again_after_it`, `a_search_with_one_tracker_held_asks_only_that_one_later`, `a_late_answer_joins_the_job_that_downloads`, `a_persons_search_waits_for_a_held_tracker`, `a_search_made_meanwhile_answers_for_the_waiting_one` (`crates/bowerbird-engine/tests/rate_wait.rs`); `an_hour_waiting_for_a_trackers_turn_is_not_stuck` (`crates/bowerbird-engine/src/task_handlers.rs`); `a_refusal_after_a_pause_waits_longer_and_a_good_answer_resets_it`, `a_turn_past_the_longest_wait_holds_a_search` (`crates/bowerbird-http/src/rate_limiter.rs`); `a_503_pauses_the_tracker` (`crates/bowerbird-indexers/tests/script_protocol.rs`)
  - Code: `Engine::untracked`, `Engine::not_searched`, `Engine::search_starts`, `waits` (`bowerbird-engine/src/engine.rs`); `IndexerProtocol::search_wait`; `task::owe`, `OwedSearch`, `Engine::wake_searches` (`bowerbird-engine/src/task.rs`); `Engine::search_queued`, `Engine::search_owed`, `held_back` (`bowerbird-engine/src/engine.rs`); `RateLimiter::search_held`, `RateLimiter::pause` (`bowerbird-http/src/rate_limiter.rs`)
- **3.39** A tracker's daily quota counts the calls its site answers, even with an error. A call that cannot reach the site does not count. Neither does a call that was waiting its turn when the site asked Bowerbird to wait, because it is never sent.

  Searches never spend the calls the tracker's feed still needs today. The feed's share is the number of polls left until midnight UTC, times the pages the last poll read. Every search spends only what is left after that share, also one you ask for. Then searches wait as in 3.38, and feed polls go on. Fetching the link of a chosen release may use the feed's share.

  Nothing is kept for the feed when:
  - the tracker has no daily quota or no feed
  - a full day of polls would need the whole quota, because then no search would ever run

  A clean restart loses no calls, because Bowerbird writes the exact count as it stops. A crash can lose at most 5, which count as used until midnight UTC.

  The tracker's page shows the calls used and left beside Used today. Agents also get those kept for the feed and those lost to a crash.
  - Tests: `searches_stop_with_exactly_the_feeds_share_left_and_the_next_poll_still_runs`, `searches_of_a_tracker_with_no_feed_spend_the_whole_quota` (`crates/bowerbird-engine/tests/feed_share.rs`); `the_feeds_share_is_the_days_polls_left_times_their_pages`, `a_waiting_call_a_pause_drops_spends_no_quota` (`crates/bowerbird-http/src/rate_limiter.rs`); `a_clean_restart_keeps_the_count_and_a_crash_loses_the_calls_counted_ahead` (`crates/bowerbird-engine/tests/feed_share.rs`); `a_clean_stop_loses_no_calls_and_keeps_those_a_crash_lost` (`crates/bowerbird-http/src/rate_limiter.rs`)
  - Code: `feed_share`, `RateLimiter::wait_search_turn` (`bowerbird-http/src/rate_limiter.rs`); `StoredFeedPaces` (`bowerbird-engine/src/follow.rs`); `AdapterIndexer::search_wait` (`bowerbird-indexers/src/script_protocol.rs`); `RateLimiter::settle` (`bowerbird-http/src/rate_limiter.rs`); `RateLimitStore::replace`; `serve` (`bowerbird/src/serve.rs`)
- **3.42** Every search stores what the trackers answered, with the date and the trackers that answered. Bowerbird keeps the last answer for each film, season or episode searched for, as long as the film or show stays.
  - Under 12 hours old, an answer can be used to download. A Library search (3.43) then does not ask those trackers again. The Tuner starts no search when every tracker it would ask has answered.
  - After 12 hours, its download links are deleted, so nothing can be downloaded from it. It serves only the estimate in Preview (2.20) and the lists on the Tuner (2.19).

  An answer from before the film or show was matched anew does not count.
  - Tests: `an_answer_under_12_hours_old_spares_the_search`, `an_old_answer_keeps_its_releases_and_no_link` (`crates/bowerbird-engine/tests/library_search.rs`)
  - Code: `last_search.rs`, `Engine::gather` (`bowerbird-engine`); table `last_search_result`
- **3.43** A save on the Tuner with its searches switched off (2.20), or an agent's, offers a search of the films and shows it can judge anew. With them on, these are the ones it searches:
  - A change to a profile's levels reaches every film and show under that profile.
  - Any other change reaches those with a held file that now wants better and did not (3.3), as after a change to the tolerance. A change to the languages reaches none (2.9).
  - It also reaches those with a held file that a release could not replace by its score before, and now may.

  So a higher upgrade threshold offers nothing. More points for a tracker leave out the files that came from it, and fewer points reach only those files. A number alone offers no search for something missing, because anything that fits the profile is taken there. Picked files (4.9) and Locked ones (2.10) are left out.

  A line under the Tuner's head then says when the values changed, and how many films and shows it would search. Search library starts the search, and Dismiss removes the line. A second save before that adds to the line.

  The search has its own page, Library search:
  - It searches one film or show at a time through the task queue, after the work you asked for and at each tracker's pace. It asks no tracker that answered in the last 12 hours (3.42).
  - It downloads nothing by itself. It judges what it finds as any search does (2.3).
  - Each better release, or release for something missing, gets a row with the reason, the sizes and the scores. A row opens to the releases compared.
  - It says for how many films and shows it found a replacement, and for how many something missing.
  - What it could not search is listed under Not searched, with the reason. For a tracker that failed, that is its name and why (3.23).

  Apply starts the downloads with the releases found, and searches nothing again. An agent can start the search, but only a person can apply it. You can press it once everything is searched, or while a tracker's limit holds the rest back. The rest then keep their files and wait for a feed. Apply takes nothing found over 12 hours ago, and replaces no file you locked meanwhile (2.10).

  Cancel drops the searches not yet made and keeps the answers. The line then shows on the Tuner again.

  The search goes on when you close the page, and after a restart. While it runs or waits for Apply, no value on the Tuner can be edited or saved. The Tuner says so, with Open and Cancel search.
  - Tests: `apply_downloads_what_was_found_and_searches_nothing_again`, `an_answer_under_12_hours_old_spares_the_search`, `apply_during_a_quota_wait_takes_what_was_found`, `a_held_tracker_alone_is_asked_later`, `a_title_no_tracker_answers_reads_not_searched` (`crates/bowerbird-engine/tests/library_search.rs`); `no_tuning_value_is_saved_while_the_library_is_searched` (`crates/bowerbird/src/tuning_save.rs`); `a_profile_save_searches_nothing_and_offers_each_title_under_it_once`; `a_number_offers_only_the_films_whose_file_it_lets_be_replaced`; `a_number_that_reaches_only_a_picked_episode_offers_no_show`; `a_language_offers_no_film`; `title_searches_keep_a_trackers_hourly_cap`; `a_held_locked_and_a_picked_film_get_no_title_search_and_a_waiting_one_no_second`
  - Code: `library_search.rs` (`bowerbird-engine/src`); `LibrarySearch` (`ui/src/pages/LibrarySearch.tsx`), `LibrarySearchLine` (`ui/src/library-search.tsx`)
- **3.44** You can connect a Prowlarr you already have, and Bowerbird uses its sites as trackers. Bowerbird works the same without one.

  To connect it, pick Prowlarr where you would pick an Adapter for a new tracker, and give its address and API key. Prowlarr then stands under the trackers with Connect, its state beside that, Edit and a delete button. The key is stored as a secret and sent only to that address. One Prowlarr can be connected at a time.

  Each torrent site switched on in Prowlarr becomes a tracker of its own, unless it has neither films nor shows. Bowerbird asks Prowlarr, and Prowlarr asks the site. In every other way it is a tracker like any other, with its own feed, searches, rate limit, seeding rule and points:
  - Its row and page show Prowlarr as its Adapter, and the Torznab Adapter's row then says Prowlarr uses it.
  - Its name, address and key follow Prowlarr. Everything else is yours to set, and stays as you set it.
  - It starts with searches for films or shows alone when the site has only those, and with its feed off when Prowlarr says the site has none.
  - Prowlarr does not give a site's seeding rules, so it starts Unmanaged (5.8).
  - Its delete button is disabled. Switch it off here, or remove it in Prowlarr.

  Bowerbird reads the list from Prowlarr every hour, when you save the connection, and when you press Run now on the schedule. A site added or switched on there appears here. One removed or switched off there goes, with the settings you gave its tracker, and its history stays. When Prowlarr does not answer, refuses the key or sends something unreadable, nothing changes and the run reads Failed. The same holds while the connection lacks its address or its key (9.12).

  A site keeps its tracker when it is renamed in Prowlarr, when it is removed and added again under the same name between two readings, and when Prowlarr moves to another address. A Torznab tracker you had already set up on a site's address in Prowlarr becomes that site's tracker.

  Deleting the connection deletes its trackers and their keys.
  - Tests: `trackers_follow_the_prowlarr_connected`, `half_a_connection_removes_no_tracker` (`crates/bowerbird/src/prowlarr.rs`); `each_indexer_becomes_a_tracker_that_loads`, `only_an_enabled_torrent_indexer_with_films_or_shows_is_used`, `it_is_searched_by_what_it_can_be_searched_by`, `a_refresh_keeps_what_the_person_set`, `one_gone_from_prowlarr_goes_and_no_other_tracker_does`, `an_id_stays_with_its_site`, `a_tracker_already_on_the_indexers_address_becomes_it` (`crates/bowerbird-indexers/src/prowlarr.rs`); `certificate_and_watch_sync_are_on_exactly_while_their_feature_is` (`crates/bowerbird-engine/tests/schedules.rs`); `ui/scripts/prowlarr.test.ts`
  - Code: `Prowlarr::refresh`, `plan` (`bowerbird-indexers/src/prowlarr.rs`); `Config::save_own` (`bowerbird-settings/src/config/items.rs`); `prowlarr_sync`, `prowlarr_saved` (`crates/bowerbird/src/schedule_work.rs`); `ProwlarrConnection` (`ui/src/pages/ProwlarrConnection.tsx`), `NewSite` (`ui/src/pages/TrackerPage.tsx`)

## 4. Choosing a release

- **4.1** Bowerbird checks every release against the same rules, whatever the profile, and then against the profile's levels. All the rules run even after one fails, and the record keeps why each release lost. Bowerbird reads 3D, language, extras, upscaling and burned-in subtitles only from the words after the title. For example, the 2D film `Piranha.3D.2010` is not 3D. It reads resolution, source, codec, audio, HDR, PROPER and REPACK from the whole name, because some names put them first. It never reads any of these from the name of the release group. For example, a group ending in SUBS says nothing about subtitles, and a group named DV is no Dolby Vision. The same holds for a group in brackets at the start. The same words before the group still count. A release is refused when:
  - It is for another film or show (4.2), or its name fits more than one (4.2).
  - It has no seeders. A release whose tracker reports no seeder count passes.
  - Its language is not on your list (4.12).
  - Its subtitles are burned into the picture. The words for this are `HC`, `SUBBED`, `HARDSUB`, `HARDSUBS`, `KORSUB` and `KORSUBS`, on every tracker. A subtitle track you can turn off refuses nothing.
  - It is in 3D: full 3D, side-by-side or over-under, in their common spellings. The quality then reads 3D, as in "Blu-ray 1080p, 3D, H.264".
  - It is a pack of extras (4.53).
  - It is a disc image, and you have not allowed files that Bowerbird cannot check (5.4). Its size does not matter.
  - Tests: `each_burned_in_word_is_refused`, `a_burned_in_word_of_the_title_is_not_refused`, `a_language_followed_by_sub_or_tekst_sets_no_audio_and_is_not_refused` (`crates/bowerbird-profiles/tests/release_languages.rs`); `a_web_film_from_a_group_ending_in_subs_has_no_burned_in_subtitles`, `an_anime_episode_from_a_fansub_group_ending_in_subs_has_no_burned_in_subtitles`, `a_group_named_for_a_quality_word_sets_no_flag`, `flags_before_the_group_still_read`, `a_hyphen_inside_a_word_is_no_group` (`crates/bowerbird-profiles/tests/group_and_hdr.rs`), `a_wanted_film_whose_only_release_is_from_a_group_ending_in_subs_is_taken` (`crates/bowerbird-engine/tests/picks.rs`); `one_reject_rejects_and_every_rule_runs`; `ranks_by_level_and_says_why_each_lost`; `three_d_in_every_common_spelling`, `a_3d_release_is_refused_and_the_same_name_without_it_passes`, `a_3d_name_reads_3d`, `a_3d_release_is_never_best_and_a_pick_takes_it`; `a_disc_image_is_refused_while_allow_unchecked_files_is_off` (`crates/bowerbird-profiles/src/builtin.rs`), `a_disc_image_is_never_chosen_or_picked_while_allow_unchecked_files_is_off`, `a_disc_image_is_judged_by_size_once_allow_unchecked_files_is_on` (`crates/bowerbird-engine/tests/picks.rs`), the disc row of `every_reader_gives_one_verdict_and_reason`
- **4.2** A release must name the film or show. The rules, in the order Bowerbird applies them:
  - An id decides first. When the tracker gives an id, Bowerbird compares it with the film's or show's own ids. One equal id is enough, even if another id differs. When the ids only differ, the release is refused.
  - The name must still fit beside an equal id. The name is read loosely here. Case, punctuation, word order and the words "the", "a", "an" and "and" do not count. It may be a whole name, one part of a name split at a colon or a dash, or a whole name among other words. So "Avengers" and "Infinity War" are both "Avengers: Infinity War".
  - One shared word is not enough. For example, a tracker may list "Quill and Lantern" with the id of another film, "Nora Quill: Paper Harbor". Bowerbird refuses that release. This check only refuses. You can turn it off with `matching.refuse_unrelated_name`.
  - With no id to compare, the name and the year decide. The name must be the main title, an alternative title, or a name the metadata service has since replaced.
  - The metadata service may add a year or a country in brackets, and a release may leave that out. A year or country that the release does give must match.
  - A release with no year can pass. A film named only by an alternative title is the exception: its release must give the year.
  - Only names in some languages count. An alternative title or a translation counts in the film's or show's own language, in a language on `engine.languages`, and in English. For example, a source may list "Quill & Lantern" as the Mexican title of the English film "Nora Quill: Paper Harbor". That title never names the film.
  - A name that the source gives with no language counts too. When the film's or show's own language is not known, all its names count. Otherwise a name in a language Bowerbird does not know does not count.
  - A film or show already stored learns the languages of its names at its next refresh. You can turn off both the language rule and the rule on the missing year with `matching.refuse_names_in_other_languages`.
  - Two films or two shows can share a name. A release that fits both is taken for neither, and its reason says so: "fits 2 films of this name". The tracker's id or a year in the release name settles it. So does your pick: the list marks such a release Same name, and you can pick it.
  - One download is never placed for two different films or shows. You cannot pick a release that another film or show is downloading.
  - Two releases can carry the same download. While the job of another film or show still works on that download, the second release waits, also through a restart.
  - If that job places anything from the download, even some episodes, the second release is refused. This holds after the download has left the client. If the job lets the download go with nothing placed, the waiting job takes it.
  - The wait also ends when the download is stuck (5.2). The second release is then refused.
  - Adding a refused release again can put a fresh copy in the client. Bowerbird removes that copy unless a job still holds the download.
  - Tests: `a_release_matches_by_name_alias_or_id`; `paper_harbor_is_not_quill_and_lantern_with_its_id`, `avengers_infinity_war_a_part_of_its_name_is_enough_with_its_id`, `cold_lasagne_a_whole_name_inside_the_release_name_is_enough_with_its_id`, `attack_of_the_clones_a_translation_counts_in_a_listed_language_only`, `with_no_id_an_alternative_title_counts_by_language_and_needs_the_year`, `paper_harbor_its_mexican_title_is_tagged_spanish`, `a_translation_and_an_alias_keep_their_language`; `a_release_naming_no_year_is_refused_beside_a_same_named_film`; `an_episode_fitting_two_shows_of_one_name_is_refused`; `one_download_is_never_placed_as_two_titles`; `a_download_another_titles_job_lets_go_of_is_taken_after_the_wait`; `a_download_placed_for_another_title_and_removed_is_refused_after_the_wait`; `a_download_partly_placed_for_another_title_is_refused_after_its_removal`; `a_download_another_title_placed_nothing_from_is_taken_after_its_removal`; `an_older_seeding_job_holds_its_download_after_seeding`; `night_garden_an_equal_imdb_id_outweighs_a_different_tmdb_id`, the tmdb-equal tvdb-different row of `a_release_matches_by_name_alias_or_id` (`crates/bowerbird-profiles/src/builtin.rs`); `a_release_naming_no_year_is_placed_only_for_the_film_it_is_picked_for`, `a_refused_add_leaves_no_copy_and_keeps_a_download_another_title_seeds`, `a_job_waiting_on_another_titles_stuck_download_gives_it_up_too` (`crates/bowerbird-engine/tests/feeds.rs`)
  - Code: `title_match`, `names_the_title`, `fits`, `same_named` (`bowerbird-profiles`); `Languages::counts_name`, `Title::names_counted` (`bowerbird-core`); `AlternativeTitles::tagged`, `Translations::tagged` (`bowerbird-upstream`); `MatchingSettings` (`bowerbird-engine`); `Engine::fetch`, `Engine::give_up_stuck`, `Engine::refuse_placed_as`, `job::download_holders`, `DownloadHolder::placed_as`, `job::other_title_running` (`bowerbird-engine`)
- **4.3** Among acceptable releases, Bowerbird takes the one that comes first on this list. Each line decides only when every line above it is tied. A job shows the parts of the chosen release's score. `release_explain` and `release_rank` give the parts for each release, and a comparison gives them for the held file too.
  1. The higher score. The score is a plain sum of points with no cap. You set each number in Settings under `scoring`. A number may be negative or positive, and 0 turns its row off. The defaults:
     - `level` +5000 for each level above the profile's lowest. So the higher level wins, unless a penalty is larger. A profile with one level adds no `level` row, and neither does a release that meets no level.
     - `on_target` +1000 at the level's target size, falling in a straight line to 0 at the level's min and at its max. A level with no min uses half its target, and one with no max uses twice its target. A level with no target gives 0. For example, in a level of 4 to 45 GB/h with a target of 10, both 7 GB/h and 27.5 GB/h get 500.
     - `full_season` +1000 for a whole season in one download. It is added once, not per episode.
     - `hdr` +200 for any HDR, only in a level that prefers HDR (2.2). The next two rows count only in such a level.
     - `dolby_vision` +50 more for a Dolby Vision layer, with or without an HDR10 base.
     - `hdr10_plus` +10 more for an HDR10+ base.
     - `recorded_from_tv` −300 for a TV recording: HDTV, PDTV, DSR or SDTV. A name that states no source is not read as a TV recording.
     - `upscaled` −1000 when the name says the picture was upscaled. An upscaled release keeps its level, so Bowerbird takes it when that level has nothing else.
     - The points of the release's language on `engine.languages`, +100 unless you set another number (4.12). The row is named by the language. A held file in a language not on the list gets none.
     - The tracker's number for films or for shows, 0 unless set (4.11).
  2. The larger size per hour of running time.
  3. A corrected re-release (PROPER or REPACK).
  4. Clearly more seeders. Only the size class counts: none, not reported, 1 to 9, 10 to 99, 100 to 999, and 1000 or more.
  5. The lower release id, whichever tracker it came from. So the same releases always give the same choice.
  - For example, take 2160p in Dolby Vision over HDR10 at 12.97 GB/h, which scores 6265. It comes before 2160p in HDR10 at 9.6 GB/h, which scores 6233. A 2160p single episode comes before a 1080p season pack.
  - The words for upscaled are `UPSCALED`, `UPSCALE`, `AI.Upscale` and `AI-Enhanced`, in any case. A bare `Ai` or `AI` just before the resolution or anywhere after it counts too, as in `BluRay 2160p PROPER Ai`.
  - The title's own words never count: `AI Love You 2022 1080p WEB-DL` is not upscaled. A bare `Enhanced` names an edition, not an upscale.
  - Tests: `each_rung_decides_only_when_those_above_are_equal`; `without_a_target_the_larger_wins`; `without_a_target_the_largest_in_range_wins`; `with_a_target_the_closest_still_wins`; `among_equals_a_trackers_points_a_proper_then_seeders_decide`; `a_full_tie_across_trackers_goes_by_release_id`, `the_language_with_more_points_wins_among_similar_releases`, `a_quality_gap_larger_than_the_languages_points_gap_wins`, `a_language_beside_another_scores_as_it_does_alone` (`crates/bowerbird-profiles/src/rank.rs`); `a_single_of_a_higher_level_beats_a_pack`; `a_season_s_missing_episodes_are_one_search`; `says_when_hdr_decided` (`crates/bowerbird-profiles/src/release_explain.rs`); `upscaled_in_the_spellings_names_use_and_never_from_the_title` (`crates/bowerbird-profiles/src/parser/quality.rs`); `american_history_x_and_armageddon_by_kc_read_as_upscaled_from_a_bare_ai`, `a_i_artificial_intelligence_and_ai_love_you_are_not_upscaled` (`crates/bowerbird-profiles/src/parser/quality.rs`); `a_release_one_level_up_wins_unless_a_penalty_outweighs_the_level`, `a_season_pack_gets_full_season_once_and_a_2160p_single_still_wins` (`crates/bowerbird-profiles/src/rank.rs`), `on_target_is_graded_down_to_the_levels_ends`, `dolby_vision_ranks_over_hdr10_by_its_score`, `each_number_is_signed_and_zero_turns_its_row_off`, `each_level_above_the_lowest_adds_its_points`, `a_score_is_the_sum_of_its_rows_however_large`, `a_held_file_a_level_down_is_replaced_whatever_the_upgrade_threshold` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `the_higher_score_then_a_proper` (`crates/bowerbird-profiles/src/release_explain.rs`), `a_trackers_show_number_adds_to_a_shows_release_and_not_to_a_films` (`crates/bowerbird-engine/tests/tracker_rules.rs`); `listed_languages_rank_by_their_points_inside_a_level`, `the_release_nearest_the_target_or_else_the_largest_in_range_is_taken`, `a_capture_scores_300_less_and_is_taken_when_it_is_best_or_alone`, `a_trackers_points_outweigh_a_source_hdr_and_size_and_never_a_level`, `hdr_scores_where_the_level_prefers_it_and_its_base_scores_nothing`, `a_held_file_is_replaced_for_hdr_by_the_score_alone`, `an_upscaled_release_loses_to_any_other_4k_and_beats_1080p` (`crates/bowerbird-engine/src/decide/choice.rs`); `a_feed_ranks_a_capture_as_a_search_does`, `hot_tub_time_machine_takes_the_4k_that_is_not_upscaled_over_the_upscaled_one` (`crates/bowerbird-engine/tests/choice_readers.rs`)
  - Code: `Rank`, `Rank::collected`, `TrackerOrder::points` (`bowerbird-profiles/src/rank.rs`); `CompiledProfile::score`, `on_target_points` (`bowerbird-profiles/src/compiled_profile.rs`); `Scoring`, `Score` (`bowerbird-core/src/points.rs`); `ScoringSettings` (`bowerbird-engine/src/scoring_settings.rs`); a start carries `engine.points` and `engine.min_increase` over: `scoring_rewrite.rs`, `a_start_carries_the_older_points_and_languages_to_their_new_keys` (`crates/bowerbird/src/scoring_rewrite.rs`); `pacing.rs` season grouping
- **4.4** Bowerbird does not take a pack that holds an episode you left out of the request. It takes narrower releases instead, and nothing when that pack is all there is. The refusal names the episode: "also holds S02E01, left out by hand". A search that took nothing for this reason says "1 season pack holds episodes left out".
  - An episode that does not keep a request open (1.6) does not rule a pack out (4.5).
  - A request made from what a show already holds (2.11) leaves out no episode by your choice. There, a pack may upgrade the held episodes though it also holds a season outside the request. Bowerbird places only the request's episodes from it. A pack that would only fill missing episodes is still refused.
  - Once you choose the request's seasons yourself, the seasons you leave out rule a pack out again. Only adding seasons, on the show's page or by asking again, does not do that.
  - For example, a show holds season 1 in 1080p and its profile allows 4K. A 4K pack of seasons 1 and 2 upgrades season 1. Under a profile that stops at 1080p, nothing is taken.
  - Tests: `a_release_holds_the_parts_it_names`; `a_pack_may_hold_an_episode_left_out_by_nobody_and_never_one_left_out_by_hand`, `a_pack_beside_an_episode_left_out_by_nobody_upgrades_and_never_only_fills`; `a_held_season_upgrades_from_a_4k_pack_that_also_holds_a_season_not_held`, `the_same_season_under_a_1080p_profile_takes_nothing`, `the_same_season_with_the_other_left_out_by_hand_refuses_the_pack`, `a_season_added_on_the_page_leaves_out_no_other`, `the_pack_wins_when_each_1080p_episode_has_its_own_4k_single` (`crates/bowerbird-engine/tests/held_season_upgrade.rs`); `a_pack_holding_a_left_out_episode_is_not_taken_and_stays_pickable` (`crates/bowerbird-engine/tests/pick_one_episode.rs`), `packs_holding_left_out_episodes_read_as_their_own_cause` (`crates/bowerbird-core/src/missed.rs`); `an_episode_held_only_in_a_pack_reads_that_the_pack_holds_episodes_left_out`; `a_pack_waits_for_every_episode_to_be_out_and_is_never_taken_over_one_left_out` (`crates/bowerbird-engine/tests/season_packs.rs`)
  - Code: `decide::held`, `PackParts` (`bowerbird-engine/src/decide.rs`); `WantRecord::held_scope`, `want::is_held_scope` (`bowerbird-wants/src/want.rs`); `RuledOut::LeftOut`, `Missed::write_words` (`bowerbird-core/src/missed.rs`)
- **4.5** Bowerbird chooses between season packs and single episodes by score (4.3), with limits on what a pack is worth taking for.
  - A pack of one season: At one level, a pack gets 1000 points for `full_season`. So it wins unless a single episode scores over 1000 points more on everything else. A release of a higher level wins by its `level` points.
  - A pack must be worth it. A pack is not taken when no season in it has at least two episodes to fill or better. Bowerbird then waits for that episode's own release. You can still pick the pack by hand.
  - A pack already in the download client: When its download is finished, it is taken for any missing episode, even for one, except one whose damaged file came from it (5.8). A pack that would only better one episode is still not taken.
  - Single episodes: When a season search takes single episodes, it takes one release for each missing episode it found, all from that one search.
  - A pack of several seasons is the last choice. It is taken only when a searched season has an episode that no narrower release at the pack's level or above holds. A narrower release is an episode release or a pack of one season. So a pack at a higher level than every narrower release is still taken.
  - A pack that would only bring episodes of other seasons waits for those seasons' own searches. For example, a search for season 1 of Tinker Comet finds `Tinker.Comet.S01-S10.COMPLETE.1080p`, which would only bring two season 5 episodes. Bowerbird passes it over. The season 5 search then takes `Tinker.Comet.S05.1080p`.
  - A pack passed over in these ways reads `narrower`. An agent's explanation judges each release alone, so it never reads `narrower`.
  - A pack of several seasons is downloaded once for every season it serves. A search that passes it over waits while the pack holds episodes of a season not searched yet. It then judges what it found again, with no second search.
  - For example, season 2 is out only inside `S01-S02`. Season 1's search then does not take its own pack. Season 2's search takes `S01-S02` for both. A season that already took its own pack keeps it, and the later pack serves only the later season.
  - What a taken pack brings: It brings every episode it fills or betters, not only the one searched for. A held file that is incomplete counts as missing. An episode whose own release is already chosen keeps that release. The pack leaves alone an episode that does not keep a request open (1.6).
  - After a pack: A release that a feed brought for an episode the pack takes is kept among the pack's other releases, even when there are already 20. The next release a feed brings ranks them all, and only the best 20 stay. Once the pack is placed, each kept release is judged against the pack's file. A better single episode is then taken as an upgrade (3.3).
  - What the record compares: For a pack that was taken, the record compares the episodes it takes. For a pack that was refused, it compares the episodes the job was for.
  - Tests: `a_pack_is_taken_for_two_missing_episodes_and_singles_for_the_rest`; `singles_of_a_higher_level_beat_a_pack_of_a_lower`; `a_pack_waits_for_every_episode_to_be_out_and_is_never_taken_over_one_left_out`; `a_search_for_better_takes_the_pack_once`; `a_season_dropped_at_once_takes_the_pack_once`, `a_season_arriving_one_by_one_takes_the_pack_once`; `a_pack_taking_an_episode_keeps_the_feeds_release_for_it` (`crates/bowerbird-engine/tests/season_packs.rs`); `a_pack_worse_than_every_held_file_is_not_chosen`, `a_pack_judged_again_worse_than_every_held_file_ends`, `a_pack_is_taken_for_what_it_fills_or_betters_and_keeps_the_better_held_files` (`crates/bowerbird-engine/tests/pack_against_held.rs`); `a_pack_of_several_seasons_filling_one_episode_in_each_is_refused`, `a_pack_of_several_seasons_is_taken_when_one_season_lacks_two`, `a_pack_in_the_client_is_taken_for_any_missing_episode`, `a_torrent_with_no_hash_or_id_is_told_by_its_name_and_size`, `a_locked_titles_missing_episodes_are_filled_by_a_pack_of_several_seasons`; `tinker_comet_takes_the_season_5_pack_and_not_the_ten_season_pack`, `a_larger_pack_of_several_seasons_loses_to_a_narrower_one_at_its_level`, `a_show_out_only_as_a_complete_pack_is_fetched_as_that_pack`, `a_pack_of_several_seasons_a_level_above_every_narrower_one_is_taken`, `a_pack_of_several_seasons_needed_for_one_season_is_taken_alone_for_both` (`crates/bowerbird-engine/src/decide.rs`); `a_pack_of_two_seasons_is_taken_once_for_each_season_that_has_not_chosen` (`crates/bowerbird-engine/tests/packs_across_seasons.rs`); `a_season_of_an_anime_is_one_search_by_name_and_each_file_is_placed_on_its_episode` (`crates/bowerbird-engine/tests/anime.rs`); `a_double_episode_file_serves_both_parts` (`crates/bowerbird-engine/tests/show_life.rs`); `a_release_is_in_the_client_while_its_job_holds_its_download` (`crates/bowerbird-engine/src/job.rs`)
  - Code: `decide::fill`, `PackParts`, `any_season_takes_two`, `narrower_first`, `served_by_a_needed_pack`, `Holder::Unsearched` (`decide.rs`); `job::unsearched_beside`, `job::in_client`, `Transition::waits_with` (`job.rs`); `decide::held` (`bowerbird-engine/src/decide.rs`); `counts_toward_done` (`bowerbird-core/src/want.rs`); `job::take_from` takes the episodes from Jobs that have not chosen; `let_go_starts` (`bowerbird-engine/src/engine.rs`)
- **4.6** A search chooses at once among what it finds. Only a release from a feed waits, so that something better can appear. Bowerbird waits `scoring.wait_for_better`, counted from when the first better release was published. That is one hour unless you set it, and one number serves every profile. It collects what else appears, then chooses among all of it. A release published longer ago than that is chosen at once. A wait survives a restart.
  - A search you ask for ends the wait, and so does a profile change. Search stays on during the wait. Bowerbird then judges what the feed brought together with what the search finds.
  - A search Bowerbird starts by itself never ends a wait.
  - A season pack taken for other episodes also takes an episode that waits (4.5).
  - A feed may bring a release for something whose own search has not run yet. That search keeps the release, also through a restart. It judges the release with what it finds and chooses at once.
  - Tests: `a_want_added_takes_a_release_published_a_minute_ago_at_once`; `it_collects_until_the_wait_ends_from_the_first_better_release`; `a_search_by_hand_during_a_wait_chooses_at_once`; `a_scheduled_search_during_a_wait_leaves_it`; `no_wait_chooses_at_once`; `a_feed_release_waits_for_the_search_job_that_holds_its_part`, `a_search_job_judges_a_feed_release_with_what_it_finds`; `a_search_asked_before_a_feeds_job_judges_keeps_the_feeds_release` (`crates/bowerbird-engine/tests/choosing.rs`); `ui/scripts/want-actions.test.ts`
  - Code: `JobRow::fed`, `JobRow::unsearched`, `job::ask`, `job::collect`, `job::offer` (`bowerbird-engine/src/job.rs`)
- **4.8** You can pick a release that the profile or a rule turns down. A pick overrules the level, the size, too few seeders, the language, burned-in subtitles, 3D, a name that another film or show shares (4.2), and a season that is still airing (10.1). A picked file is placed even when it is below the level its release claimed, no better than your file, in another language, without sound, or of another length (2.6, 5.40, 5.42).
  - When the pick is made: Bowerbird uses the answers of the list you picked from for 30 minutes, with no second search. After that, or after a restart, it searches once more. A name no tracker lists any more is then refused before anything starts. When you pick while adding a request, a release that cannot be picked is refused before the request is added. A pick is refused while no media path can take the film or show, for example when its media path is not loaded (8.4).
  - What a pick replaces: A pick for a held film, season or episode replaces the held file, even with a release of a lower level. The old file goes only after the new one passes its check (5.4). A pick that fails keeps the old file.
  - A pick takes its episodes from a search that has not chosen yet. It also replaces a running download that holds what you asked for (1.24). It is refused as already downloading when it is that same release, when no one download can give way for it, or while that download is moving into the library (5.15).
  - What a pick does to the request: A pick reopens the request, or makes one. So it can bring back a canceled request or a season the request leaves out. A Locked film or show stays Locked.
  - The list is judged under the profile of the film or show. One with no profile is judged under your default profile (2.7).
  - A person's pick also takes a release Bowerbird reads as one for another film or show, or as extras (4.53), because the person can know better than the name. The list still shows Other Title or Extras. Extras are taken for the film, or for the episodes asked for of the season the name gives.
     - The file is checked as any picked file is (5.4). Its own name is not refused for the reason the person overruled. A name that gives another episode still is.
     - An agent's pick cannot take either. An agent reads the same name Bowerbird did, so it knows no better.
  - A pick cannot take any of these:
     - a release that also holds an episode the request leaves out, unless you opened the list for that episode or its season;
     - a release refused before. One that is only Blocked, because its download was canceled (5.15) or stuck (5.2), or someone picked another release over it (1.24), can be picked. So can one that is Unsure (4.20);
     - a release that would replace a file shared with an episode it does not hold;
     - a disc image, when you have not allowed files Bowerbird cannot check (5.4).
  - Tests: `a_3d_release_is_never_best_and_a_pick_takes_it`; `a_pick_wins_over_the_search_its_add_started`; `the_only_release_a_full_season_is_said_and_a_pick_takes_it`; `a_pick_replaces_the_running_download`; `a_lower_release_picked_for_a_held_film_replaces_it_and_stays_until_asked`, `a_pick_that_ends_unplaced_leaves_the_held_file_as_it_was`, `a_pick_on_a_locked_title_with_no_want_makes_one_an_agent_picks_on_again` (`crates/bowerbird-engine/tests/held_picks.rs`); `a_pick_reopens_a_canceled_film_and_takes_it`, `title_create_naming_a_season_the_want_leaves_out_takes_that_pack`, `title_create_naming_a_season_a_download_holds_says_it_is_running`, `title_create_naming_what_no_tracker_lists_for_a_canceled_film_is_refused` (`crates/bowerbird-engine/tests/pick_reopens.rs`); `a_ruled_out_release_is_listed_picked_placed_and_kept_until_search_now`, `a_pick_of_no_release_one_not_listed_or_an_agents_of_another_film_is_refused_before_adding`, `a_person_adds_a_film_with_another_films_release` (`crates/bowerbird-engine/tests/picks.rs`); `a_person_picks_another_titles_release_or_extras_and_an_agent_may_not`, `another_episode_in_a_persons_pick_is_refused_and_not_picked_again`, `extras_of_another_season_are_not_pickable` (`crates/bowerbird-engine/tests/person_picks.rs`); `a_persons_pick_of_another_film_or_extras_is_checked_before_the_held_file_goes` (`crates/bowerbird-engine/tests/held_picks.rs`)
  - Code: `not_pickable`, `KEPT_FOR`, `Engine::pick`, `Engine::listed`, `pick_parts`, `Subject::running`, `Engine::profile_of` (`bowerbird-engine/src/pick.rs`); `want::ask_pick` (`bowerbird-wants/src/want.rs`); `process_and_place` checks a picked file with no profile and retires the held one; `Engine::overruled` (`bowerbird-engine/src/engine.rs`)
- **4.9** A file you picked is your choice. No better release replaces it until you search now, pick again or change the profile. A file Bowerbird chose may still be upgraded.
  - A pick that is still downloading stays your pick when you search now or change the profile. After a profile change, the record says "pick kept".
  - A pick is refused like any other release when the client refuses its download, when it is stuck (5.2), or when its file fails a check of 5.4. When you hold no file for that film or episode, Bowerbird then takes the next best release at once, and you need to do nothing.
  - A pick that fails or is canceled leaves the held file as it was. That file is marked picked only if it was before.
  - A pick that is moving into the library cannot be canceled, and stays your pick (5.15).
  - In Shadow, Bowerbird records the picked release as a Shadow choice and downloads nothing. The recorded pick stands for the file: a better release takes its place only after you search now, pick again or change the profile.
  - A pick covers only the film, the episode or the episodes of the pack you picked. The rest of a show may still be upgraded.
  - Tests: `a_pick_the_client_refuses_gives_way_to_the_next_best`; `in_shadow_a_picked_release_is_recorded_and_nothing_is_added`; `a_better_release_replaces_a_pick_in_shadow_only_once_asked_for`, `an_episode_picked_in_shadow_leaves_the_others_to_better_releases` (`crates/bowerbird-engine/tests/shadow.rs`); `a_part_stored_without_picked_reads_as_not_picked`; `a_pick_that_ends_unplaced_leaves_the_held_file_as_it_was`, `a_canceled_then_a_failed_pick_keep_an_earlier_pick`, `a_pick_being_placed_cannot_be_canceled_and_stays_picked` (`crates/bowerbird-engine/tests/held_picks.rs`); `a_pack_missing_an_episode_places_the_rest_and_a_later_search_finds_it` (`crates/bowerbird-engine/tests/show_life.rs`); `search_now_and_a_profile_change_keep_a_running_pick` (`crates/bowerbird-engine/tests/picks.rs`); `unlocking_a_show_searches_only_for_better_files_and_keeps_a_pick` (`crates/bowerbird-engine/tests/locked_upgrades.rs`); `no_locked_or_picked_file_is_offered_for_an_upgrade` (`crates/bowerbird-wants/src/want.rs`); `a_ruled_out_release_is_listed_picked_placed_and_kept_until_search_now` (`crates/bowerbird-engine/tests/picks.rs`)
  - Code: `PartRecord::picked`, `want::available` (`bowerbird-wants/src/want.rs`); `Engine::refuse`, `Engine::watch` (`bowerbird-engine/src/engine.rs`); `job::start_picked`, `job::ask_cancel`, `job::forget_picks` (`bowerbird-engine/src/job.rs`)
- **4.10** You can use a tracker for some films and shows only. With no rule, a tracker is used for every kind its Adapter searches. A rule can only narrow that: it names films or shows, and may name tags. The film or show must have every tag of the rule.
  - Bowerbird never searches a tracker for a film or show it is not used for, so no call is spent. It passes over that tracker's feed releases for that film or show. The Compare page reads such a release as ruled out, not as not seen.
  - A job checks these rules at the moment it chooses. So a release that a tracker listed before you narrowed it is left out, not refused.
  - On the tracker's page, Films and Shows are switches. "Only for following tags" opens one tag list, used for both. The save waits while both switches are off or the tag list is empty. Saved rules that the switches cannot show keep their own rows.
  - A film or show that no tracker is used for reads No Tracker. No search starts for it, so it takes no turn from others.
  - A tracker whose Adapter has no search (3.8) is not asked, and no search waits for its answer. When a film or show has only such trackers, no search starts for it. It keeps its state, because a feed may still bring it, and its page gives No Tracker as the reason nothing is searched.
  - Tests: `used_for_follows_the_issues_examples`; `the_adapters_search_kinds_bound_it_and_a_rule_only_narrows`; `a_tracker_used_for_shows_only_is_never_searched_for_a_film`; `a_pick_with_no_tracker_used_for_the_title_is_refused`; `a_feed_release_from_a_tracker_not_used_for_the_title_is_passed_over`; `a_title_no_tracker_is_used_for_reads_no_tracker_and_starts_no_search`, `a_title_whose_only_tracker_has_no_search_is_followed_and_never_searched`, `a_new_tracker_without_a_search_queues_none_for_what_is_missing` (`crates/bowerbird-engine/tests/tracker_rules.rs`); `a_want_only_a_feed_brings_reads_missing_and_not_searched` (`crates/bowerbird-engine/tests/want_states.rs`); `a_search_stands_without_a_tracker_that_has_no_search` (`crates/bowerbird-engine/tests/release_rank.rs`); `a_flag_waits_for_no_tracker_without_a_search` (`crates/bowerbird-engine/tests/must_finish.rs`); `a_grab_from_a_tracker_not_used_for_the_title_reads_ruled_out`; `a_tracker_saved_before_search_for_and_points_reads_with_neither`; `ui/scripts/search-for.test.ts`; `a_release_collected_before_its_tracker_was_switched_waits_until_it_is_back` (`crates/bowerbird-engine/tests/hunt_trackers.rs`)
  - Code: `Tracker::used_for`, `Searching::search_for` (`bowerbird-indexers/src/tracker.rs`); `Engine::gather`; `Engine::untracked`; `plugins::has_indexer`, `plugins::is_searched`; `IndexerProtocol::searched_for`; `Engine::judge` (`bowerbird-engine/src/follow.rs`); `FeedReject::passed_over`; `decide::used`; `ui/src/search-for.ts`
- **4.11** A tracker has two numbers, one for films and one for shows. Bowerbird adds the number to the score of every release the tracker lists for that kind (4.3), and to the score of a file that came from it (2.3). Each number may be negative or positive, and is 0 unless you set it. So you can weigh a liking for a tracker against size, HDR and the rest. A release of a higher level still wins, unless the trackers' numbers differ by more than the level is worth. When the tracker of a held file is not known, trackers' numbers count for neither side.
  - Tests: `a_trackers_show_number_adds_to_a_shows_release_and_not_to_a_films` (`crates/bowerbird-engine/tests/tracker_rules.rs`); `a_trackers_show_points_are_for_shows_and_its_film_points_for_films` (`crates/bowerbird-indexers/src/tracker.rs`); `a_trackers_points_outweigh_a_source_hdr_and_size_and_never_a_level` (`crates/bowerbird-engine/src/decide/choice.rs`)
  - Code: `Tracker::points` (`bowerbird-indexers/src/tracker.rs`); `TrackerOrder::points` (`bowerbird-profiles/src/rank.rs`); `decide::tracker_order`; `Provenance` (`bowerbird-profiles/src/compiled_profile.rs`)
- **4.12** The setting `engine.languages` lists the audio languages to take, each with its points. Bowerbird takes only a release whose language is on the list, for every film, show and profile. A language you add starts at 100 points. The default list is `original` alone, at 100. `original` means the film's or show's own language. The order of the list means nothing.
  - One release can hold several languages. It holds every language its name states, and the one its tracker category states (4.50). `HUN.ENG` holds Hungarian and English.
  - One of them counts. That is the listed language with the most points. At a tie it is the first the name states. When none is on the list, it is the first the name states, and the release is refused. The counted language gives one row of the score (4.3).
  - The film's own language counts as the original. So `HUN.ENG` for an English film is in the original, and is taken by default. Bowerbird reads the own language from the metadata source, and a language tag on the film or show counts too. A regional form counts as its base language: Brazilian Portuguese is the original of a Portuguese film.
  - A release that states no language is in the original. This includes a bare `MULTi` or `DUAL`. Beside a named language, `MULTi` or `DUAL` adds no original: `MULTi.VFF` is French.
  - A release that states only another language is in that language. `HUN` alone is Hungarian, and so is `HUNDUB`.
  - Some trackers use a language to mark a dub added to the original. The tracker's Adapter names that language in `added_dub`. A release there that states only that language holds the original too, so `original` takes it. The file proves it only once it is read (5.40).
  - German `ML` names English too: `GERMAN.ML` holds German and English.
  - A language code just before the group is a language, not part of the group. `DTS-HUN-RLS` is Hungarian, from the group `RLS`.
  - A language in an episode's own title does not count. `S01E01.The.French.Lesson.1080p` is in the original.
  - A language beside a subtitle word names subtitles, not audio. `HUNSUB`, `ENG.SUB` and `ENG.Tekst` state no audio language. A `|` keeps the two apart: `Ukr Eng | Sub Ukr` holds Ukrainian and English.
  - Tests: `film_cases` (`crates/bowerbird-profiles/tests/parser_cases.rs`); `a_release_is_in_the_listed_language_with_the_most_points_the_first_at_a_tie`; the bare MULTi row of `every_reader_gives_one_verdict_and_reason` (`crates/bowerbird-engine/tests/readers_agree.rs`); `a_release_in_the_films_own_language_is_the_original`; `the_titles_own_language_includes_its_regional_variants`; `only_a_release_in_a_listed_language_is_taken`; `the_titles_own_language_is_the_original`; `a_lone_hun_is_hungarian_only`, `only_known_dub_words_name_the_audio`; `languages_must_list_one_and_each_once`; `every_language_with_a_word_has_codes_that_reach_its_tag`; `a_show_reads_languages_after_the_episode_title`, `a_language_beside_a_subtitle_word_is_not_audio`; `a_name_that_states_nothing_is_judged_as_the_original`, `a_language_followed_by_sub_or_tekst_sets_no_audio_and_is_not_refused` (`crates/bowerbird-profiles/tests/release_languages.rs`); `a_language_code_before_the_group_is_a_language` (`crates/bowerbird-profiles/tests/group_and_hdr.rs`); added dub: `a_download_with_a_wanted_or_unstated_track_among_several_is_kept`, `the_same_name_on_another_tracker_is_refused`, `a_download_heard_only_in_an_unwanted_language_is_refused_and_another_taken` (`crates/bowerbird-engine/tests/heard_languages.rs`), `every_release_carries_hungarian_as_the_added_dub` (`crates/bowerbird-indexers/tests/example_form.rs`); `by_default_only_a_release_in_the_titles_own_language_is_taken`, `an_episode_title_naming_a_language_is_the_original` (`crates/bowerbird-engine/src/decide/choice.rs`); `an_open_wants_file_in_a_language_with_fewer_points_takes_the_most_from_a_feed` (`crates/bowerbird-engine/tests/choice_readers.rs`)
  - Code: `Languages` (`bowerbird-core/src/language.rs`), the ISO 639 code table `CODES` (`bowerbird-upstream/src/metadata_types/language.rs`), the Rule `languages` (`bowerbird-profiles/src/builtin.rs`); `language::after_episode`, `is_subtitles` and `is_code` (`bowerbird-profiles/src/parser/language.rs`), `is_group` (`bowerbird-profiles/src/parser/group.rs`)
- **4.13** Some shows have other episode orders besides the aired one, like a DVD order (6.7). The same season and episode number can then mean different episodes. Bowerbird reads a release's number in every order that has it. The aired reading stands unless something in the release rules it out. A release that follows a numbering no source has is still taken by its aired number.
  - Published too early. A release published more than a day before its aired episode aired is not that episode. If exactly one other reading had aired by then, the release is that one.
  - Published right after another reading aired. A release published within 3 days after exactly one other reading aired is that episode. This needs the aired episode to have aired more than 30 days before.
  - The name says it. When the words after the number are the name of exactly one of the readings, the release is that episode.
  - The aired order has no such number. The release is the one episode the other orders give, unless that is a special. A special needs one of the signs above.
  - When these signs disagree, or none settles it, the release is Unsure (4.20).
  - A number that means only an episode in no aired season names no episode, and the release is not taken.
  - Bowerbird places a file under its episode's aired numbers, whatever its name says.
  - A show with no other orders, or whose orders give the same numbers, is searched and read by its aired numbers alone. That holds for its season packs too.
  - When the source sends no orders at a refresh, Bowerbird keeps the last ones until the show is matched again.
  - Season packs are read by their file lists (4.15).
  - Tests: `a_disc_order_that_differs_takes_every_release_as_before`; `an_early_copy_is_unsure_and_a_late_one_is_its_aired_episode` (`crates/bowerbird-engine/tests/readings.rs`); `a_single_is_the_episode_its_date_or_its_number_alone_points_at`; `a_name_in_the_release_or_a_fresh_double_places_each_file_by_its_reading` (`crates/bowerbird-engine/tests/readings.rs`); `the_words_after_the_episode_tag_may_be_its_name`; `what_no_reading_settles_is_left_until_a_hand_pick` (`crates/bowerbird-engine/tests/readings.rs`); `a_fill_with_no_orders_keeps_the_last_until_a_rematch`; `a_show_whose_releases_follow_the_aired_order_is_asked_once`; `a_season_is_asked_by_each_season_another_order_gives_it` (`crates/bowerbird-engine/tests/readings.rs`)
  - Code: `Orders`, `Orders::read`, `Orders::read_numbers` (`bowerbird-core/src/reading.rs`); `decide::named`, `decide::held`; `read_as` (`bowerbird-engine/src/engine.rs`); `episode_matcher::match_files`; `want::fill_in`, `want::rematch`
- **4.14** A search asks each tracker for an episode or a season by its aired numbers first. If nothing that tracker returned holds any of what was asked, the search tries the other episode orders that number it differently. It asks one order at a time and stops once something found holds it.
  - A season is asked by each season that the other order spreads it over.
  - Each different number costs one call to that tracker. So an episode that three orders number three ways costs at most three calls. The extra calls of 3.4 come on top.
  - What such a search finds is judged by 4.13, and a season pack by 4.15 and 4.41. A matching number alone takes nothing.
  - Choose asks the same way, for an episode, for a season, and for a show not added yet.
  - A list for one episode asks by episode number. It shows season packs only from a tracker that ignores the episode number, or one that had nothing for the episode and was then asked for its season (3.4). The season's own list shows season packs.
  - Tests: `an_episode_is_found_by_another_orders_number` (`crates/bowerbird-engine/tests/readings.rs`); `a_season_is_asked_by_each_season_another_order_gives_it`; `a_season_is_asked_by_another_orders_season_after_the_aired_one` (`crates/bowerbird-engine/tests/readings.rs`); `an_episode_three_orders_number_apart_is_asked_three_times_at_most` (`crates/bowerbird-engine/tests/readings.rs`); `an_episodes_list_asks_another_orders_number_after_the_aired_one` (`crates/bowerbird-engine/tests/readings.rs`); `a_magnet_let_through_waits_for_a_pick` (`crates/bowerbird-engine/tests/readings.rs`)
  - Code: `queries_after`, `any_held`, `Engine::gather` (`bowerbird-engine/src/engine.rs`); `Orders::numbers_of` (`bowerbird-core/src/reading.rs`); `Engine::gather` (`bowerbird-engine/src/engine.rs`); `Engine::ask_trackers` (`bowerbird-engine/src/pick.rs`)
- **4.15** Bowerbird reads a season pack's file list before it places anything from the pack. For a torrent file, it reads the list when it fetches the file, before the download is added. That reading stands, even if the season has finished by the time the download completes. For a magnet, it reads the list when the download completes, with the season as it is then. It keeps that list, so it does not download the same pack again to learn what it holds. For a show with other episode orders, the list can change which episodes the pack holds:
  - A pack whose files all have a number in its aired season is that aired season, with the one exception below.
  - When a file's number is past the end of the aired season and another order has it, the aired reading is out. The pack is then the season of the one other order that has every file.
  - Its files go to the episodes they are in that order, under their aired numbers. The job takes those episodes if they are missing. The job's own episodes go back to missing.
  - A file whose number is in no order says nothing.
  - The pack is Unsure (4.20) when two other orders fit its files, or none does.
  - The pack is Unsure when the fitting order would put a special inside a season.
  - The exception: a pack can be a whole season of another order but only part of its aired season. It is Unsure when that aired season has finished, with every episode out (6.1). While the season still airs, the aired reading stands.
  - Tests: `a_torrent_lists_its_files_under_its_name`; `a_pack_is_read_with_its_season_as_it_is_when_its_files_are_first_known` (`crates/bowerbird-engine/tests/readings.rs`); `a_pack_whose_files_its_aired_season_lacks_is_the_season_another_order_names` (`crates/bowerbird-engine/tests/readings.rs`); `a_pack_that_fits_two_other_orders_is_unsure_until_a_pick` (`crates/bowerbird-engine/tests/readings.rs`); `what_no_reading_settles_is_left_until_a_hand_pick` (`crates/bowerbird-engine/tests/readings.rs`); `a_whole_season_of_another_order_inside_a_finished_aired_season_is_unsure`; `a_half_pack_of_a_season_still_airing_is_taken_as_today` (`crates/bowerbird-engine/tests/readings.rs`); `a_file_no_order_numbers_says_nothing`
  - Code: `torrent_files` (`bowerbird-core/src/torrent_hashes.rs`); `Engine::file_list`, `Engine::fetch`, `Engine::watch` (`bowerbird-engine/src/engine.rs`); `JobRecord::listed`; `Orders::read_pack`, `Orders::season_parts`, `Named::Pack` (`bowerbird-core/src/reading.rs`); `under_another_order`, `read_as` (`bowerbird-engine/src/engine.rs`); `file_numbers`, `names_another` (`bowerbird-library/src/episode_matcher.rs`)
- **4.20** A release is Unsure when Bowerbird cannot tell which episodes it holds: its number (4.13) or its file list (4.15) fits more than one reading, or none. Bowerbird does not download an Unsure release on its own.
  - The job's steps and the release list say Unsure, with the readings, such as "S03E01 or S00E01".
  - On the show's page, a missing episode reads Unsure beside Missing when its last search found only Unsure releases for it.
  - You can pick an Unsure release from the list of an episode or a season. The pick takes the one reading that holds all you picked, else the only reading that holds any of it. When no single reading does, the release stays Unsure.
  - Tests: `what_no_reading_settles_is_left_until_a_hand_pick`; `an_early_copy_is_unsure_and_a_late_one_is_its_aired_episode` (`crates/bowerbird-engine/tests/readings.rs`); `a_pack_that_fits_two_other_orders_is_unsure_until_a_pick` (`crates/bowerbird-engine/tests/readings.rs`)
  - Code: `pick_parts`; `decide::missed`, `Missed::unsure`; `want::unsure`; `PartWord` (`ui/src/title-seasons.tsx`); the `unsure` Refusal in `decide::judge`
- **4.41** A pack's season number is read as the aired season first. When that aired season holds none of the episodes searched for, Bowerbird reads the number in the other episode orders. For example, a pack named `S01` can be the DVD order's season 1, which is aired season 3. Bowerbird may take such a pack for the episodes in that season.
  - It places the pack only by what its file list says (4.15).
  - The pack fills or betters every episode of that season that the request covers, as any season pack does (4.5).
  - The job's step, the season's release list and `release_explain` compare it with the same held files.
  - The pack is refused when its files read as the aired season after all, when they name no episode, or when none of their episodes is wanted. That costs one torrent file and no download, and the pack is not fetched again.
  - As a magnet, the pack is Unsure before it is added, because its files cannot be read yet. You can pick it (4.20).
  - Tests: `a_season_is_asked_by_another_orders_season_after_the_aired_one` (`crates/bowerbird-engine/tests/readings.rs`); `a_pack_under_another_order_betters_the_held_files_of_its_season_in_every_reader` (`crates/bowerbird-engine/tests/pack_against_held.rs`); `a_pack_let_through_whose_files_are_not_the_season_is_refused_once`; `a_disc_season_spanning_aired_seasons_costs_one_torrent_file` (`crates/bowerbird-engine/tests/readings.rs`); `a_magnet_let_through_waits_for_a_pick` (`crates/bowerbird-engine/tests/readings.rs`)
  - Code: `decide::named`, `decide::held`, `decide::reads`
- **4.45** When you pick a season pack of a show with other episode orders, Bowerbird first settles which season the pack is for.
  - A pick by name, as an agent makes, goes by the episodes the request covers. The pack is the aired season of its number when the request covers any of that season. Else it is another order's season of that number that the request covers, and the pick does not ask for the aired season. Else it is the aired season, which the pick then asks for.
  - A pick by name searches by the number in the name. It refuses a pack whose number no aired season has.
  - A pick from a list goes by the episodes the list is for. It picks no missing episode of another season. A pack that holds none of the list's episodes, in the aired order or in another, cannot be picked from that list.
  - A list also offers a pack whose number no aired season has, when another order's season of that number holds the list's episodes (4.41).
  - A row in the list judges a pack for the same episodes as its pick. So the row says what picking it does.
  - Tests: `a_pick_by_name_reads_a_pack_as_decide_does`; `a_pack_no_aired_season_has_is_picked_from_a_list_only` (`crates/bowerbird-engine/tests/readings.rs`); `a_pick_by_name_reads_a_pack_as_decide_does` (`crates/bowerbird-engine/tests/readings.rs`); `a_pick_from_a_seasons_list_reads_a_pack_for_that_season` (`crates/bowerbird-engine/tests/readings.rs`)
  - Code: `pick::named`, `decide::pack_parts`; `pick::pick_parts`, `pick::judge`; `pick::judge`
- **4.50** A tracker category can state a language, and a release holds that language beside those its name states (4.12). For example, on one tracker a category ending in `_hun` holds Hungarian audio. So `ENG` in a `_hun` category holds English and Hungarian. A second language costs a release no points. A name that states no language, in a `_hun` category, holds Hungarian. It also holds the original when that tracker marks Hungarian as an added dub (4.12). A release from a category that states no language is judged by its name alone.
  - Some categories say only that the audio is not English. Such a release is a dub of a film or show whose own languages are all English. For any other film or show, it is in the original. You cannot choose "not English" in the languages setting.
  - `release_explain` says where each language came from: `name`, `category`, or `tracker` for the original beside an added dub.
  - A release keeps the category it was listed under, in the tracker's own words, such as `film_hun`. A job's judged release and `release_explain` show it beside the languages. A release judged before Bowerbird kept categories shows none.
  - Tests: `a_category_language_beside_a_named_one_holds_both` (`crates/bowerbird-profiles/tests/release_languages.rs`); `a_hun_category_carries_hungarian_to_the_release` (`crates/bowerbird-indexers/tests/example_form.rs`); `every_shipped_adapter_yields_its_fixtures_listings` (`crates/bowerbird-indexers/tests/fixtures.rs`), on the hand-written search-dubbed fixture; `a_feed_rejects_category_language_gives_its_reason` (`crates/bowerbird-compare/tests/compare_list.rs`); `a_release_in_the_films_own_language_is_the_original` (`crates/bowerbird-engine/tests/release_rules.rs`), `every_shipped_adapter_yields_its_fixtures_listings` on `crates/bowerbird-indexers/adapters/example-token/fixtures/feed.json`, `not_english_is_a_dub_only_of_an_english_title` (`crates/bowerbird-core/src/language.rs`), `not_english_is_no_language_a_person_lists` (`crates/bowerbird-engine/src/engine_settings.rs`); `a_release_listed_under_a_category_shows_that_category` (`crates/bowerbird-profiles/tests/release_languages.rs`), `a_judged_release_keeps_its_tracker_category_and_an_older_step_reads_without` (`crates/bowerbird-engine/tests/release_rules.rs`); `an_added_dub_stated_alone_holds_the_original_too` (`crates/bowerbird-profiles/tests/release_languages.rs`); `a_category_language_counts_beside_the_name` (`crates/bowerbird-engine/src/decide/choice.rs`); `a_held_files_language_is_read_from_its_release_or_its_own_name` (`crates/bowerbird-engine/tests/choice_readers.rs`)
  - Code: `ParsedRelease::listed_as`, `ReleaseLanguage::of`, `Parser::parse_release` (`bowerbird-core`); the Listing's `language` (`bowerbird-indexers/src/listing.rs`); `Release::category_language`, kept on `FeedReject` and `MediaFile`; `Language::NotEnglish` in `Languages::audio`; `chosen_language` (`bowerbird-core/src/language.rs`); `Release::category`, the Listing's `category`, `StepDetail::Judged`'s `category`
- **4.51** A release for another film or show reads Other Title, whatever its size. The search, the release list and the request all say so, and never that it is outside the profile. Bowerbird never names such a release as the closest one a request has seen. When nothing else was seen, the request names no closest release. A release that fits more than one film or show (4.2) reads Same name, whatever its size.
  - Tests: `another_shows_releases_are_never_the_closest` (`crates/bowerbird-engine/tests/other_titles.rs`); `another_titles_release_with_no_level_reads_its_title_rule` (`crates/bowerbird-profiles/src/release_explain.rs`); `a_film_naming_another_year_is_refused_and_one_naming_none_passes` (`crates/bowerbird-engine/src/decide/choice.rs`)
  - Code: `decide::judge` reads `title_match` first, and `same_named` before the Levels; `decide::missed`
- **4.52** A search, the Choose list, an agent's `release_explain` and a profile's Check (`profile_check`) judge a release by one rule. Given the same facts, each gives the same verdict and the same reason.
  - `release_explain` can name a film or show in the library. It then matches the release by the alternative titles, year and ids of that film or show, as a search does. It judges each release as a pick of that name would be judged, against the files held.
  - A held file counts by its stored quality and by the HDR in its headers, not by its name. The file's tracker counts. A picked file, a file of a Locked film or show, and a shared file are kept as in a search. Only the Choose list leaves Lock out (2.10). The release is measured over the stored running time.
  - When given, a release's publish time helps to read its episode number (4.13), and its tracker ids settle which film or show it is (4.2). A row on the Compare page carries those ids.
  - A release refused for its language names every language it holds: `Italian, German audio`.
  - The Check applies only the rules that read the name alone: language, burned-in subtitles, 3D, extras and disc images.
  - The Check judges the language when you name the film or show, or give its own languages. Without them, it judges the language only when the name and category state none and `engine.languages` takes the original. A bare `MULTi` states none. In every other case its answer says the language was not judged.
  - Given the film or show, the Check judges the language as Choose does. Given the tracker's added dub too, it reads a name with only that dub as 4.12 says.
  - Tests: `every_reader_gives_one_verdict_and_reason`, `release_explain_matches_a_release_to_a_title_as_decide_does`, `profile_check_given_a_title_judges_its_language_as_pick_release_does` (`crates/bowerbird-engine/tests/readers_agree.rs`); `every_reader_compares_with_the_held_file_as_it_is_stored` (`crates/bowerbird-engine/tests/held_side.rs`); `a_held_films_facts_read_the_same_in_every_reader`, `a_held_episode_a_double_may_not_replace_reads_why_in_every_reader` (`crates/bowerbird-engine/tests/explained_as_decided.rs`), `a_single_is_the_episode_its_date_or_its_number_alone_points_at` (`crates/bowerbird-engine/tests/readings.rs`)
  - Code: `ProfileCheck::rule_reason` through `release_explain::judge` (`bowerbird-profiles/src/profile_check.rs`)
- **4.53** A release named as a pack of extras holds no film and no episode. It fills no request under any profile. Only a person's pick takes it (4.8). Its reason says "extras, names no episode". This check is always on.
  - For a show, the name gives a season, then a word like Extras, Bonus or Featurettes, and no episode number.
  - For a film, the name gives the title and year and then such a word, like `Dune.Part.One.2021.EXTRAS.1080p`.
  - A film or show whose own name holds such a word still takes its releases.
  - A special with an episode number, like `S00E01`, is an episode, even when its own name says Bonus or Behind the Scenes.
  - An OVA is outside the show's numbered episodes, and its number counts only the OVAs. So a name that says OVA, OAD, NCOP or NCED names no episode, unless it gives a season and an episode number, or an air date. `Harbor - 01 - OVA` and `Harbor - 01 - Special` are not episode 1, and the reason says "names no episode". With one season and no episode number, like `S02 OVA - 01`, it is extras. A scan reads the files in the library by the same rule, and takes a bare number in a Specials folder for no episode.
  - A pack that holds the episodes and extras, like `S01-S05 + Extras`, `S01-S03 OVA`, `01-12 + OVA` or `01-12 with OVAs`, is still a pack of its numbered episodes.
  - The size per hour of a season pack is measured over every episode the pack holds.
  - Tests: `an_extras_pack_is_refused_for_a_season_or_an_episode_want`, `a_season_pack_of_a_show_named_with_an_extras_word_is_a_pack`, `a_season_packs_size_per_hour_in_a_step_is_over_every_episode_it_holds` (`crates/bowerbird-engine/tests/extras_pack.rs`); `a_pack_of_extras_is_not_a_season_pack` (`crates/bowerbird-profiles/src/parser/show.rs`); `a_pack_of_extras_is_turned_down_with_its_reason` (`crates/bowerbird-profiles/src/release_explain.rs`); `a_film_release_named_as_extras_is_refused_and_the_next_is_taken` (`crates/bowerbird-engine/tests/extras_pack.rs`); `a_film_named_as_extras_after_its_year_is_extras` (`crates/bowerbird-profiles/src/parser/film.rs`); `a_wanted_special_with_an_episode_number_is_not_extras` (`crates/bowerbird-engine/tests/extras_pack.rs`); `an_ova_is_never_a_numbered_episode` (`crates/bowerbird-engine/src/decide.rs`); `extras_are_refused_and_a_title_with_an_extras_word_is_not` (`crates/bowerbird-engine/src/decide/choice.rs`)
  - Code: `names_extras` (`bowerbird-profiles/src/parser/name.rs`); `is_special` (`bowerbird-profiles/src/parser/show.rs`); `ParsedRelease::matchable_absolutes` (`bowerbird-core/src/parsed_release.rs`); the film parser's `extras` (`bowerbird-profiles/src/parser/film.rs`); `ChainDecision::rejects_whole` (`bowerbird-profiles/src/rule_chain.rs`); `ParsedRelease::is_season_pack` (`bowerbird-core/src/parsed_release.rs`); `reject_extras` (`bowerbird-profiles/src/builtin.rs`); `decide::held` (`bowerbird-engine/src/decide.rs`)
- **4.54** Every comparison of a release with a held file gives its reason as one constant, such as `score_up` or `level_up`. A search, the release list, `release_explain` and Compare all serve the same constant and the same facts. The API and MCP give it in one short line, such as `score_up · 0 → 250 · S04E01–E03`. Every page shows that line with the constant in its own fixed words, such as "Higher score: 0 → 250, S04E01–E03".
  - The table: Under the line, a table sets the held file against the release, one row per fact. The facts are level, source, HDR, size per hour, language, tracker and score. On a page the table is open. It shows the deciding row and the facts that differ, but never the tracker. The deciding row stands out only when the release would replace the held file (2.3).
  - The held file's column is headed Your file and comes first. The release's is headed New file. The score row shows the total alone. HDR that Bowerbird has not read yet reads "unread".
  - When the release would replace the held file (2.3) and the two sides differ in a number, a third column, Diff, gives the release less the held file. Otherwise the page shows no Diff. The column covers the score, the size per hour and the levels. The score also shows the upgrade threshold (2.3), as in `+271 · needs +200`. A comparison stored before Bowerbird kept the threshold shows the score alone.
  - Each size shows the target of its own level. A target that both sides share shows once, under the row's label.
  - Shows: Episodes with the same reason and the same held facts share one line, and their held sizes read as one range. A page shows one comparison per season. It averages sizes and scores over the episodes, each episode weighing the same. Every other fact, and the reason, is what most episodes have. A file shared with other episodes keeps its own line.
  - A job shows each comparison once, on its Found row.
  - The chosen release: Activity's chose row shows why the release was chosen, beside its name. The job shows it under Why chosen. For example, "higher Level, best of 2 that passed" means the level decided, among two acceptable releases. A release you picked shows its name alone. A canceled download keeps the reason it was chosen for.
  - An incomplete held file is compared too, as `held_incomplete`. Its level reads Incomplete, such as "Priority 2, 1080p, Incomplete". The release fills it whatever the other facts say.
  - Tests: `each_reason_serves_its_constant_and_the_deciding_fact` (`crates/bowerbird-profiles/src/compiled_profile.rs`); `three_parts_of_a_pack_with_one_verdict_read_as_one_line`, `a_picked_file_reads_picked` (`crates/bowerbird-engine/src/decide.rs`); `a_comparison_reads_the_same_on_a_page` (`crates/bowerbird-core/src/words.rs`); `every_reader_gives_one_verdict_and_reason_for_the_tolerance` (`crates/bowerbird-engine/tests/readers_agree.rs`); `a_not_seen_grab_carries_bowerbirds_verdict` (`crates/bowerbird-compare/tests/compare_list.rs`); `the_release_chosen_event_carries_the_chosen_steps_reason` (`crates/bowerbird-engine/tests/release_rules.rs`); `an_incomplete_held_file_is_compared_as_incomplete_and_still_filled` (`crates/bowerbird-engine/tests/too_short.rs`), `an_incomplete_held_file_reads_incomplete_and_a_choice_over_it_reads_missing` (`crates/bowerbird-compare/tests/compare_list.rs`); `each_side_reads_against_its_own_levels_target`, `an_incomplete_held_file_has_no_target_and_the_release_keeps_its_own` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `a_comparison_stored_with_one_target_reads_it_as_the_held_sides` (`crates/bowerbird-core/src/comparison.rs`); `without_a_target_the_score_and_the_minimum_increase_decide` (`crates/bowerbird-profiles/src/compiled_profile.rs`), `ui/scripts/words.test.ts`
  - Code: `CompiledProfile::upgrade` (`bowerbird-profiles/src/compiled_profile.rs`); `decide::grouped` (`bowerbird-engine/src/decide.rs`); `words::comparison_line` (`bowerbird-core/src/words.rs`); `Comparisons` (`ui/src/comparison.tsx`); `comparisonWords`, `differenceCell`, `litFact`, `reasonWords`, `chosenWords` (`ui/src/words.ts`)

## 5. Downloading and placing files

- **5.1** Bowerbird sends downloads to the download client under a category of its own, which in Transmission, Deluge and rTorrent is a label. It never touches a torrent outside that category. In the folder the download client saves in, Bowerbird only reads, but for the small file of 5.48 and the folder `.bowerbird-seed` of 5.51. A download is removed through the download client. rTorrent deletes no files, so there Bowerbird deletes the files of the download it removes, and the folders that leaves empty.

  When Bowerbird removes a download with its files, the files stay if another torrent in the download client, in any category, uses one of them. They also stay if the download client does not say whether one does. The download itself is removed all the same.

  Each media path has a download folder, as Bowerbird sees it. A download is saved in the download folder of the media path its film or show goes to (5.31), by the path the path mappings give it in the download client. No save takes a new or edited media path without one, from a page, setup or an agent. One saved by an older build or written by hand may lack it. Its row says Required (5.35), and the other media paths can still be saved. The downloads for a media path without a folder, or with one no mapping gives the download client, or with one Deluge or rTorrent does not have, are not added: they wait, with a warning that says which it is, and the others go on. The folder is picked when the download is added. A later change of it, or of where the film or show goes, does not move the download.
  - Tests: `a_torrent_already_held_is_claimed_only_in_the_category`; `a_download_is_saved_in_the_folder_of_its_titles_media_path`, `tags_given_on_asking_pick_the_media_path_and_its_download_folder`; `a_title_with_no_folder_to_download_into_waits_and_the_others_go_on` (`crates/bowerbird-engine/tests/download_folders.rs`); `deluge_takes_no_folder_it_does_not_have` (`crates/bowerbird-indexers/tests/deluge_flow.rs`), `rtorrent_takes_no_folder_that_is_missing` (`crates/bowerbird-indexers/tests/rtorrent_flow.rs`); `a_media_path_saves_only_with_a_download_folder` (`crates/bowerbird/src/save_path_overlap.rs`); `ui/scripts/placement-rules.test.ts`; `a_folder_no_mapping_gives_qbittorrent_adds_nothing`, `qbittorrent_says_its_default_folder` (`crates/bowerbird-indexers/tests/qbittorrent_flow.rs`); `an_add_carries_the_label_and_the_folder_as_transmission_sees_it`, `a_torrent_already_held_is_claimed_only_with_the_label`, `the_list_and_a_remove_leave_other_labels_alone` (`crates/bowerbird-indexers/tests/transmission_flow.rs`); `the_list_and_a_remove_leave_other_labels_alone` (`crates/bowerbird-indexers/tests/deluge_flow.rs`); `a_removal_with_files_deletes_what_the_torrent_names_and_nothing_else`, `a_removal_leaves_a_foreign_torrent_and_a_path_out_of_the_download` (`crates/bowerbird-indexers/tests/rtorrent_flow.rs`); `another_torrent_over_the_same_file_is_found` (`crates/bowerbird-indexers/tests/qbittorrent_flow.rs`, `crates/bowerbird-indexers/tests/transmission_flow.rs`, `crates/bowerbird-indexers/tests/deluge_flow.rs`, `crates/bowerbird-indexers/tests/rtorrent_flow.rs`), `a_download_inside_the_library_out_of_sight_or_shared_keeps_its_files` (`crates/bowerbird-engine/tests/file_safety.rs`); `a_folder_here_goes_to_the_client_only_as_a_path_that_reads_back` (`crates/bowerbird-indexers/src/client_paths.rs`)
- **5.2** Bowerbird gives up on a release, and at once tries the next best one, when:
  - its torrent file is not the one the tracker listed, or the tracker answers that it does not have it
  - the download client cannot read the torrent file, or takes none that large
  - the download disappears from the download client
  - the download arrives far smaller than the tracker promised
  - its downloaded file fails a check (2.6, 5.4, 5.17, 5.40, 5.42)
  - its download was already placed for another film or show (4.2)
  - its download is stuck.

  There is no limit on how many releases it tries in a row. Bowerbird does not choose a release it gave up on again, unless you clear the refusal with Forget and search (7.11).

  A download is stuck when it gains less than 1% of its size a day, for 7 days. One that never got any data counts the same. The settings are `downloads.least_daily_progress` and `downloads.stuck_after`. Only time that the download client calls it downloading counts. The 7 days start again after it was paused or queued. The count goes on after a restart.

  The schedule `stuck_downloads` checks every hour (3.7). It cancels each stuck download, and the release reads Blocked for that film or show, with the reason. You can still pick it (4.8). A check does nothing when the download client does not answer, or in the first hour after Bowerbird starts, by Run now too. A stuck download that must finish stays (5.47).

  If the download client does not answer when a download should be removed, or cannot remove it, Bowerbird tries again and goes on with the others. It stays if another request still uses it.

  A fault of the download client itself, like a full disk, gives up on no release. The download waits until the fault is fixed. It also waits when the tracker refuses your key or sign-in for the torrent file.
  - Tests: `a_torrent_file_is_added_only_when_it_is_the_one_listed`; `a_release_not_added_vanished_or_far_too_small_is_refused_and_the_next_tried`; `a_link_that_answers_4xx_refuses_the_release`; `ten_refusals_in_a_row_and_the_eleventh_is_taken`; `a_stuck_download_is_canceled_at_its_limit_and_the_next_tried`; `a_stuck_download_with_nothing_else_is_canceled_and_searched_for_once`; `a_client_that_does_not_answer_skips_the_check`; `a_release_given_up_on_is_not_taken_from_a_feed`; `a_download_the_client_stops_on_its_own_error_waits`; `a_download_in_progress_is_removed_from_the_client_left_and_queued_again_in_the_new_one`, `the_new_client_gets_the_release_once_the_old_ones_files_are_deleted`, `the_new_client_gets_the_release_a_moment_after_the_files_are_gone`, `a_download_no_job_holds_is_added_anew_not_taken_as_finished`, `a_shared_download_is_removed_once_when_its_client_gets_another_address`; `a_download_that_cannot_be_removed_holds_back_no_other`; `a_stuck_download_canceled_while_the_client_is_down_is_removed_later` (`crates/bowerbird-engine/tests/download_faults.rs`); `only_what_rtorrent_cannot_read_refuses_the_release` (`crates/bowerbird-indexers/tests/rtorrent_flow.rs`); `a_refusal_after_collecting_searches_afresh_and_takes_the_next` (`crates/bowerbird-engine/tests/choosing.rs`)
- **5.3** The web UI shows each download's progress, speed and time left as the download client last reported them. It says how long ago that was once it is more than 5 seconds. While a page is open and a download runs, Bowerbird asks the download client every 2 seconds. With no page open, it does not ask for this. Every page updates itself as things happen, without a reload. A page that may have missed an update reads its data again.
  - Tests: `a_fresh_stream_says_reload_at_the_newest_event_then_follows_the_log`; `a_reconnect_resumes_after_the_last_event_seen_in_order`; `a_reconnect_says_reload_for_the_nudges_sent_while_it_was_away`, `a_stream_whose_nudges_lagged_says_reload`, `a_nudge_that_finds_the_queue_full_becomes_a_reload`; `running_downloads_are_read_every_two_seconds_only_while_a_live_stream_is_open`
  - Code: `live::run` (`bowerbird/src/events/live.rs`); `Engine::read_live_progress` (`bowerbird-engine/src/live_progress.rs`)
- **5.4** Bowerbird checks every downloaded video before it goes into the library. It refuses:
  - a video it cannot read, or an empty one
  - a video shorter than the file itself says it is, because it was cut short
  - a sample: a film under 20 minutes with no listed running time, or an episode under 3 minutes
  - a film under half its listed running time
  - a video whose name says another episode or show, or says an OVA or extras (4.53) when the episode is not a special. A person's pick can overrule the show and the extras (4.8)
  - a video in a format Bowerbird cannot check, like a disc image, unless `storage.allow_unchecked_files` is on.

  More checks are in 5.17 (films in pieces), 5.40 (audio) and 5.42 (length of a replacement).

  A film between half and all of its listed time is placed, because cuts and editions differ. The setting `matching.refuse_film_under_half_length` turns the half-time check off. A film then needs only 20 minutes.

  An episode is never too short by its listed time, because that may be only the show's usual length. A warning an older scan raised for that reason closes at the next scan.

  The name check is always on and applies only to episodes. A shortened show name counts as the same show. So does a name that starts with the release group, like `grp-shw.s01e03`. Another show's name after the group is still another show.

  A warning is raised, and stays until a good file is placed, when a video is refused because it is a film under half its time, cut short or empty. A sample raises none. The warning names what was expected, what was found, and the release.
  - Tests: `verify_table`; `an_avi_sample_is_refused_like_a_matroska_one`; `only_under_half_is_short`; `names_another_table`; `an_ova_is_not_a_numbered_episode` (`crates/bowerbird-library/src/episode_matcher.rs`); `a_loose_video_beside_a_subtitle_archive_is_placed_as_without_it`; `unpack_table`; `nothing_to_write_asks_for_no_room`; `no_room_says_what_the_whole_run_needs` (`crates/bowerbird-files/src/process/unpack.rs`); `a_rar_member_over_4_gib_is_read_whole`; `a_compressed_rar_set_is_placed`; `a_scene_release_with_videos_named_by_its_group_is_placed`; `a_scene_pack_holding_another_shows_episode_is_refused` (`crates/bowerbird-engine/tests/scene_names.rs`); `a_scanned_episode_is_incomplete_by_its_bytes_never_by_its_listed_time` (`crates/bowerbird-engine/tests/too_short.rs`); `a_right_episode_is_placed_though_under_half_its_listed_time_or_unnamed`; `a_sample_another_episode_or_show_or_one_under_its_levels_size_is_refused` (`crates/bowerbird-engine/tests/wanted_episode.rs`); `known_running_time_refuses_under_half_and_has_no_cap`; `an_unread_file_is_placed_only_when_the_setting_allows` (`crates/bowerbird-engine/tests/flow.rs`); `a_downloaded_video_is_refused_with_a_warning_only_when_certainly_short` (`crates/bowerbird-engine/tests/too_short.rs`); `an_unpacked_video_is_moved_into_the_library_and_the_download_is_untouched`, `a_failed_unpack_refuses_the_release_and_leaves_nothing_behind` (`crates/bowerbird-engine/tests/file_safety.rs`); `a_film_or_episode_in_rar4_or_rar5_volumes_is_placed_and_verified` (`crates/bowerbird-engine/tests/scene_releases.rs`); `what_a_switch_refuses_is_placed_with_it_off` (`crates/bowerbird-engine/tests/replace_checks.rs`)
  - Code: `verify::verify` (`bowerbird-engine/src/verify.rs`), `Unpack`, `needed_unread` (`bowerbird-engine/src/engine.rs`); `episode_matcher::names_another` (`bowerbird-library/src/episode_matcher.rs`); `Incomplete::of_running` (`bowerbird-core/src/incomplete.rs`); `verify::verify` (`bowerbird-engine/src/verify.rs`); `warn_incomplete` (`bowerbird-library/src/file_warnings.rs`)
- **5.5** Bowerbird puts a film or show in a folder named `Title (Year)`, unless it already has a folder (8.11). A film's file is named `Title (Year) [WEBDL-2160p][HDR10].mkv`: its title, its year, its quality and its HDR, if any. Episodes go in season folders under their show, as `Season 01/Title - S01E05 [WEBDL-1080p].mkv`. An episode of a show tagged `daily` is named `Title - 2024-02-18 - Episode Name WEBDL-1080p.mkv`, and one of a show tagged `anime` `Title - S01E05 - Episode Name WEBDL-1080p.mkv`.

  Settings > Storage changes these names: the folder of a film, a show, a season and the specials, and the files of films and episodes. A name is text with values in braces, as `{title} ({year})`. A value that is missing goes with the brackets around it, or with the space or dash before it. Under each name stands an example of what it gives. A changed name counts for new folders and new files only (8.11). Their headings on the page say newly added, and the `?` beside each says that existing ones keep their names.

  Names of newly added files is a list of rules. Each has a kind, one or more conditions on tags as in an automation (5.50), and a name. It ships with a rule for shows tagged `daily` and one for shows tagged `anime`, which you can change or delete. The first rule that matches names the file, and arrows change the order. When none matches, the name for every other show or every other film counts. These two are always there. A rule is edited in a dialog, and the page's Save keeps it. A name with the air date alone is passed over for a special, an episode without an air date and a file of several episodes. A name with the absolute number alone names only what a scan would find by that number. So it is passed over for a special, an episode without such a number and a show not tagged `anime`, and also when a scan would read another number in the title or in the episode's name. The next rule that matches then counts.

  A name is refused unless:
  - A film's or show's folder starts with `{title} ({year})`. Only an id can follow, as `[tmdbid-1]` or `{tmdb-1}`.
  - A film's file starts with the title and then the year.
  - An episode's file has its season and episode, as `S01E05` or `1x05`. In a rule, the air date can stand in their place, or the absolute number where a scan reads it back, as in `Title - 005`, `Title - Episode 005` or `[Group] Title 005`. `Title 005` is refused, since a scan reads it as a season and an episode. So is `Title - S02 - 029`.
  - A season's folder is written as `Season 01`, `Series 1` or `S01`. The folder of the specials is `Season 00`, `S00` or `Specials`.
  - Tests: `a_film_is_named_by_its_title_year_quality_and_hdr`; `an_episode_goes_in_its_season_folder`; `a_multi_episode_file_names_them_all_and_reads_back`; `a_name_follows_its_format`, `a_rule_names_the_files_of_the_shows_its_tags_match`, `an_absolute_number_alone_names_what_a_scan_finds_by_it`, `names_read_back_whatever_the_format`, `an_example_is_what_a_file_gets` (`crates/bowerbird-library/src/naming.rs`); `a_format_a_scan_could_not_read_is_refused` (`crates/bowerbird-library/src/name_format.rs`); `a_rule_is_refused_at_the_field_that_is_wrong`, `a_new_rule_by_a_number_a_scan_misreads_is_refused` (`crates/bowerbird-library/src/naming_settings.rs`); `a_name_by_a_number_a_scan_misreads_is_refused_by_a_plan_and_a_save` (`crates/bowerbird/src/settings_save.rs`); `an_anime_name_comes_over_where_a_scan_reads_it_back` (`crates/bowerbird-compare/src/import/source_name.rs`); `ui/scripts/naming.test.ts`
- **5.6** Bowerbird finds out how to put a file in the library by trying, each time it places one:
  - First a hard link. The library file and the download are then one file on disk. It takes no extra space, and the download keeps seeding.
  - Where a link is refused, it asks the filesystem for a clone, a file that shares the download's disk blocks. When the filesystem answers that the download is not on disk yet, it waits two seconds and asks again, three times in all.
  - Where a clone is refused, it asks the kernel to copy the file. The filesystem then shares the blocks or copies them.
  - Where that is refused too, an ordinary copy. So a file is placed on any disk that takes writes, also one without hard links, such as exFAT.

  The job says what became of the file, in the same words everywhere: hard link, shared or copy. A clone is shared. A copy by the kernel is shared when both folders are on the same ZFS pool, and a copy otherwise. A file unpacked by Bowerbird is moved and reads move.

  Nothing about the filesystem is set or shown. A media path saved with its filesystem by an older version loads as before, and what it says is ignored.

  Bowerbird tests whether it can write to each media path. It writes nothing to a read-only one:
  - A film or show is refused when you ask for it only if it would go there, by its kind and tags or because you picked that media path. The tags are yours and the ones Bowerbird gives it (5.7), as far as they are known when you ask. A read-only media path that is the last for a kind (5.31) does not stop one that goes elsewhere.
  - A request already there reads read-only, and nothing downloads for it.
  - You are warned once. The warning stays until you accept it or the drive can be written.

  It tests at the start, when you add a media path or change its path, and at once when a media path refuses a file. One that is not loaded (8.4) is tested once it is. A read-only one is tested again every 10 minutes. So one that turns read-only while Bowerbird runs is known without a restart.

  A media path with no room for a file raises one Warning, which reads Full. It names the largest file or archive that did not fit, and closes once the path has room for it. A download that waits for room raises it too (5.49). If you set it aside, it returns for a larger file, or when the path fills up again.

  In Shadow, Bowerbird does not test for writing, and counts no media path as read-only. A film or show there is searched and chosen for like any other.
  - Tests: `each_method_is_tried_in_order_and_the_first_that_works_places`; `a_clone_of_a_file_not_on_disk_yet_is_tried_again`; `a_clone_never_ready_goes_on_to_copy_file_range`; `between_datasets_of_one_pool_copy_file_range_places_it`; `a_pool_it_cannot_name_is_tried`; `a_real_placement_takes_the_hard_link`; `with_neither_it_is_placed_and_still_never_replaces`; `a_media_path_saved_with_its_filesystem_loads_and_its_file_is_left_as_it_is`; `what_an_older_build_warned_of_and_nothing_raises_now_is_closed`; `a_probe_leaves_nothing_and_always_copies`; `a_media_path_it_may_not_write_is_read_only_and_untouched`; `a_failed_placement_makes_its_media_path_read_only_when_the_probe_cannot_write`, `a_film_is_refused_only_when_its_tags_send_it_to_the_read_only_media_path`, `a_full_media_path_has_one_warning_until_the_file_has_room` (`crates/bowerbird-engine/tests/read_only.rs`); `in_shadow_the_folder_check_does_not_probe_and_leaves_nothing` (`crates/bowerbird-engine/tests/folder_check.rs`); `in_shadow_a_read_only_media_path_is_decided_and_nothing_is_written_under_it`
- **5.7** Bowerbird comes with ten automations (5.52) that tag films and shows:
  - Genres gives each genre, Language the original language, and Decade the decade.
  - Show type gives the type of a show, such as `miniseries` or `documentary`, but not `scripted`.
  - Stand-up gives `standup`, Documentary `documentary`, Animation `animation` and Kids `kids`, when the genre or a keyword names it. A close word counts too, such as `family` for kids or `animated` for animation.
  - Daily gives `daily` to a talk or news show.
  - Anime gives `anime` to a show from Japan with the genre anime or animation.

  `daily` and `anime` change how a show is searched (3.35) and how its files are named.

  They are put in at the first start, once. From then on they are yours to change, turn off or delete, and a new version of Bowerbird changes none of them. None gives the country, studio or network, or says that a film is a film. An automation of yours can (5.50).

  Tags are compared by their letters and digits alone. `stand-up`, `standup` and `stand up` are one tag everywhere: in the tags of a media path, a tracker's tags, filters, and when you add or remove one. A film or show keeps the spelling it got first.

  Where you type several tags in one field, a comma separates them. A space does not, so `talk show` is the one tag `talk-show`.
  - Tests: `the_shipped_automations_tag_what_a_title_is` (`crates/bowerbird-automations/src/tests.rs`); `a_stand_up_special_from_tmdb_is_tagged_standup`; `a_name_without_its_accent_finds_the_film`; `a_show_with_its_anime_tag_taken_off_is_searched_by_season_and_episode`; `stand_up_standup_and_stand_up_are_one_tag` (`crates/bowerbird-core/src/tag.rs`); `a_rule_matches_a_tag_in_any_spelling`; `an_adopted_film_with_one_fit_gets_what_the_source_says_and_serves_it` (`crates/bowerbird-engine/tests/adopted.rs`)
  - Code: `SHIPPED` (`bowerbird-automations/src/shipped.rs`); `media_path_choice::choose` (`bowerbird-library`); `MediaPaths` (`ui/src/pages/SettingsBlocks.tsx`), `movedPast` (`ui/src/placement-rules.ts`); `Tag` (`bowerbird-core/src/tag.rs`); `hasTag`, `tagsOf` (`ui/src/placement-rules.ts`)
- **5.8** Each tracker has a seeding rule, which says when Bowerbird removes a finished download from the download client. The library file always stays.
  - Unmanaged is the default. Bowerbird removes no finished download by itself, and the download client's own limits apply. A question mark beside the word says so.
  - Under Managed, with `seeding.enabled` on, Bowerbird removes a finished download once it reaches the share ratio or the seed time you set. On Downloads, a question mark beside the rule says so. You choose whether one is enough or both are needed.

  The rule also covers a finished download that did not end in the library:
  - one whose release was refused after it finished
  - one whose request you canceled while it read No place (1.5)
  - one whose files could not be read or placed.

  When the release is not to blame, the download stays while the film or episode is still wanted, even past its rule. A later search can then place it with no second download. A season pack with only some of its episodes placed stays the same way until the rest have a file. A locked film or episode that has a file does not keep it.

  A missing episode is placed from a finished download that Bowerbird still has in the download client, before a new one is chosen. For example, the disk was full, and only the last episode of a pack was not placed.
  - It happens at the next search for the episode, or when a feed brings a release of it. No tracker has to list the download again, and its tracker can be off.
  - The profile and the rules must still allow the release.
  - An episode that already had a file from that download is not placed from it again. Its file is damaged or gone, so a search or a feed brings it as usual. While a damaged file is there, such as Cut short or Empty, this also holds when a tracker lists that download again. A film with a damaged file follows the same rule. The film or episode then comes from another release.
  - When the fault is in the download, such as a missing file, its release is refused. The search then goes on and chooses a new one.
  - When the disk is still full, the download stays and nothing new is downloaded. It is placed once there is room (5.49).
  - A release that the feed brought is judged against the placed file. A better one is then taken as an upgrade (3.3).
  - What the download does not hold is searched for as usual.

  Two cases do not follow the rule. A download that never finished is removed at once. So is a download you cancel directly (5.15).

  When a job fails and Bowerbird cannot tell whether its download finished, the download counts as finished. It then keeps seeding for as long as its tracker asks.

  Two trackers can offer the same torrent, and the download client keeps one download for it. Bowerbird removes that download only once every rule that holds it is met. Several downloads can also seed the same files (5.51).

  On Downloads, a seeding rule links to its tracker's page, where the rule is set. A download kept for a film or show you removed still links to it, with Removed beside the name.
  - Tests: `removing_a_download_leaves_the_library_file_however_it_was_placed` (`crates/bowerbird-engine/tests/removed_downloads.rs`); `a_placed_download_goes_once_its_tracker_s_rule_is_met`; `a_placed_download_follows_its_tracker_s_rule_as_saved_now` (`crates/bowerbird-engine/tests/downloads.rs`); `a_trackers_seeding_rule_is_refused_beside_its_field` (`crates/bowerbird/src/settings_save.rs`); `the_first_start_moves_the_downloads_seeding_settings_onto_each_tracker` (`crates/bowerbird/tests/kept_state.rs`); `a_refused_download_shows_seeding_until_removed`; `a_refused_complete_download_seeds_out_its_tracker_s_seed_time`; `refused_or_canceled_after_completing_goes_as_its_tracker_s_rule_says`; `an_incomplete_download_let_go_is_removed_at_once_under_every_rule`; `an_unplaced_download_stays_while_its_film_is_wanted_then_goes_by_its_rule`; `an_unplaced_download_goes_by_its_rule_once_its_film_has_another_file_or_is_locked`; `a_download_saved_inside_the_library_goes_with_its_files_kept`; `a_download_whose_files_the_client_cannot_name_seeds_out_with_its_files_kept`; `a_seeding_out_download_its_job_placed_from_waits_for_both_rules`; `a_seeding_out_download_its_job_fetches_again_waits_for_every_rule`; `a_pick_refused_or_stalled_under_a_seed_time_of_0s_goes_at_once` (`crates/bowerbird-engine/tests/seeding_out.rs`); `a_download_another_job_seeds_out_stays_for_its_trackers_rule`; `a_partly_placed_pack_stays_until_the_rest_is_placed_from_it`, `missing_episodes_are_placed_from_the_download_in_the_client_before_a_new_one`, `what_no_download_in_the_client_holds_is_searched_for` (`crates/bowerbird-engine/tests/feeds.rs`); `a_damaged_episode_is_not_placed_again_from_the_pack_it_came_from`, `a_damaged_film_is_not_placed_again_from_the_download_it_came_from` (`crates/bowerbird-engine/tests/fetched_again.rs`); `a_strangers_file_at_the_kept_files_path_is_neither_adopted_nor_replaced` (`crates/bowerbird-engine/tests/kept_files.rs`); `each_entry_a_job_seeds_out_holds_the_download_on_its_own` (`crates/bowerbird-engine/src/job.rs`); `unmanaged_is_the_default_and_ignores_what_was_saved_under_it` (`crates/bowerbird-indexers/src/tracker.rs`)
  - Waits on #14: a local run, by hand
  - Code: `SeedingWords` (`ui/src/common.tsx`); `DownloadSummary::indexer_id`; `Engine::kept_download` (`bowerbird-engine/src/engine.rs`)
- **5.9** After Bowerbird places, moves or deletes files, it tells every connected Jellyfin and Plex which folders changed, so they rescan only those. If one cannot be reached, Bowerbird tells it later.
  - When more than 100 folders changed at once, Jellyfin rescans everything, and Plex rescans the whole of each library that has one of them.
  - A folder in none of Plex's libraries is not sent. A Plex library that has never had a file is scanned whole, because Plex skips a rescan of one folder there.
  - When Jellyfin or Plex sees the files under other paths than Bowerbird, its connection has path mappings. Each says which Path in Bowerbird is which Path in Jellyfin or Plex.
  - While a path mapping points into none of Plex's libraries, Plex's Connect shows a cross and says so. When a folder under that mapping changes, Activity says so too, and Plex is told of that change and the later ones once the mapping is corrected.
  - Tests: `jellyfin_is_told_the_folder_a_film_is_placed_in_and_deleted_from`; `jellyfin_down_is_told_once_it_answers` (`crates/bowerbird/tests/engine_jellyfin.rs`); `a_folder_refresh_names_the_folder_as_jellyfin_sees_it`; `a_failed_announce_is_retried_and_shows_as_failing_once` (`crates/bowerbird/tests/jellyfin_sink.rs`); `a_season_pack_is_one_folder`; `a_failure_keeps_the_changes_and_waits_longer_each_time`; `plex_rescans_the_changed_folders_in_the_sections_that_hold_them`; `a_folder_under_a_wrong_mapping_is_sent_once_the_mapping_is_corrected`; `a_test_reads_each_plex_in_the_client_state_words` (`crates/bowerbird/tests/plex.rs`); `keeping_one_of_two_videos_makes_it_the_films_file_and_drops_the_other` (`crates/bowerbird-engine/tests/library_doctor.rs`)
- **5.10** In Shadow, Bowerbird chooses a release exactly as it would in Active and records the choice. It adds nothing to the download client and downloads no film or episode. This also holds for a release you pick and for one a search for what is missing finds.

  It may still get a release's torrent file from the tracker, to tell whether the release is the file held (2.21).

  Compare shows the choice. You can pick any release that Choose lists, as in Active, the choice too. Your pick takes the choice's place, and is yours as in 4.9. The film, episode and request read as they would without the choice, so a missing film reads Missing. A held file stays.

  A choice is recorded once and then waits:
  - A better release found later is recorded as a new choice in its place, but not in place of your pick (4.9).
  - Search asks the trackers, for a choice you picked too. The choice waits until they answer, and only a better release takes its place.
  - Search in Organize Library (8.40) asks the trackers for a waiting choice in the same way, but not for one you picked. So does a save on the Tuner that starts its searches (2.20).
  - Once a new file is on disk for everything the choice was for, the choice is dropped. The film or show is then treated like any other with that file, upgrades included.
  - When Bowerbird starts in Active, it drops each choice, chooses again, and then downloads.

  A waiting choice is judged again once after each start, and when its profile or the file it would replace changes. Bowerbird then judges the releases it already has and searches no tracker. A choice you picked is not judged again.
  - A choice it would still take keeps waiting, with its comparison brought up to date. It lets go of episodes it no longer fills or improves.
  - A choice it would no longer take is dropped, and Compare no longer shows it.
  - Tests: `a_choice_judged_again_lets_go_of_the_episodes_it_no_longer_betters` (`crates/bowerbird-engine/tests/pack_against_held.rs`); `what_a_search_in_shadow_takes_is_recorded_not_added`; `a_pick_over_a_waiting_shadow_choice_is_recorded_in_its_place`, `a_season_pack_is_picked_over_a_shadow_choice_for_each_episode` (`crates/bowerbird-engine/tests/shadow_client.rs`); `a_pack_takes_an_undecided_jobs_episode_and_leaves_a_chosen_one`; `a_season_choice_waits_for_the_episodes_still_without_a_file`; `a_file_adopted_between_decide_and_the_shadow_round_ends_the_wait`; `a_want_whose_held_file_is_incomplete_reads_missing_once_its_search_took_a_release_in_shadow` (`crates/bowerbird-engine/tests/too_short.rs`); `a_saved_profile_that_rates_the_held_file_higher_ends_the_shadow_choice`, `a_held_file_read_as_hdr10_is_scored_again_under_the_waiting_choice`, `a_step_stored_without_a_comparison_is_judged_again_at_start` (`crates/bowerbird-engine/tests/judged_again.rs`); `a_choice_judged_again_reads_its_latest_step_and_one_no_longer_taken_is_gone`; `a_pack_choice_shows_only_on_the_episodes_it_still_holds`, `a_kept_search_follows_bowerbirds_own_job_for_its_release` (`crates/bowerbird-compare/tests/compare_list.rs`); `a_feed_choice_is_recorded_once_and_added_only_after_a_restart_in_active`, `an_upgrade_choice_waits_beside_the_held_file_until_a_new_one_appears`, `a_better_release_is_a_new_choice_and_a_file_on_disk_ends_the_wait`, `a_better_release_replaces_a_pick_in_shadow_only_once_asked_for`, `an_episode_picked_in_shadow_leaves_the_others_to_better_releases`, `search_now_asks_the_trackers_while_a_shadow_choice_waits`, `search_now_on_a_show_in_shadow_covers_the_episodes_with_a_choice`, `a_search_of_many_titles_covers_a_waiting_shadow_choice_but_no_pick` (`crates/bowerbird-engine/tests/shadow.rs`)
  - Code: the Fetch arm of `Engine::advance`, `Engine::shadow_waits`, `search_choices` (`bowerbird-engine/src/engine.rs`); `job::shadow_parts` (`bowerbird-engine/src/job.rs`); `job_outcome` (`bowerbird-wants/src/want.rs`); `PartActivity::new` (`bowerbird-core/src/want.rs`); `withdrawn`, `held_parts`, `compare` (`bowerbird-compare/src/compare_list.rs`)
- **5.11** Shadow's recorded choices survive a restart and an upgrade. Every choice still waits. None is recorded twice, even when Bowerbird stops in the middle of choosing.

  One setting switches between Shadow and Active, and saving it restarts Bowerbird. Going to Active and back to Shadow keeps the record of every earlier choice.

  A download added while Active still finishes in Shadow:
  - It is removed when it is canceled or when its seeding rule says so (5.8).
  - When it is stuck (5.2) or disappears, Bowerbird chooses the next release as in Active but only records it. Back in Active, that replacement is downloaded once.
  - Tests: `a_stuck_download_from_active_has_its_next_try_recorded_in_shadow`; `a_download_from_active_that_vanishes_in_shadow_has_its_next_try_recorded`; `a_cancel_in_shadow_removes_only_a_download_added_while_active`; `a_download_from_active_seeds_out_in_shadow_and_its_file_stays` (`crates/bowerbird-engine/tests/shadow_client.rs`); `a_saved_mode_restarts_serve_and_the_next_start_runs_in_it`; `waiting_choices_survive_a_restart_once_each_and_a_better_one_is_still_a_choice`; `a_restart_mid_round_records_the_choice_exactly_once`; `shadow_then_active_then_shadow_leaves_what_the_switch_table_says`; `shadow_picks_wait_across_restarts_and_active_decides_afresh` (`crates/bowerbird/tests/kept_state.rs`); `a_shadow_choice_reads_back_and_an_older_record_has_none`
- **5.12** In Shadow, Compare sets Bowerbird's choices beside what Sonarr and Radarr grabbed. Each film or episode reads one word, from the latest choice on each side.

  Matched means both latest choices have the same release name. It also covers a grab of theirs that Bowerbird judged by that exact name and found no better than the file it held. Both sides then kept one file, and the reason is `same_as_their_file`.

  Differed means anything else, including a row where one side chose nothing. The row marks what differs:
  - the release name, always, when both sides chose
  - the quality, when the two names give another source, resolution or remux
  - the HDR, when the two names give another HDR, or only one gives any
  - the tracker, when neither side's name for it contains the other's
  - the size, when both sides give one and they are not equal
  - the side that chose nothing.

  Episodes that both sides took from one season pack show as one row.

  Compare starts for Radarr and for Sonarr apart, once Bowerbird can judge what that app grabs. That app's import is in, a feed was read, and no scan is left. Until then the app has no row. What it grabbed before that is no row and is in no count, also after a new version. A release Bowerbird chose for that film or episode is still a row, however far back the list reads.

  A film or episode whose own first search for what is missing (3.2) has not run yet is no row when they grab it. Its row comes once that search has run. One that needs no such search is a row at once.

  For each of their grabs of an episode, agents read which numbers its name gives: `S03E01`, a pack `S03`, `episode 149` or an air date. The page shows them only when the name gives another episode than the row's, as in `Named S03E01`.
  - Tests: `only_grabs_from_when_their_app_is_compared_are_rows`; `a_grab_is_a_row_once_its_own_first_search_has_run`; `compare_begins_once_the_import_is_in_and_a_feed_is_read` (`crates/bowerbird-compare/tests/poller.rs`); `each_word_is_counted_newest_first`; `first_says_bowerbird_by_38m_when_its_choice_came_38_minutes_before_the_grab`; `a_season_choice_against_ten_single_grabs_of_the_same_pack_is_one_row`; `bowerbird_nothing_says_why_and_each_cause_is_counted`; `a_grab_for_a_canceled_held_film_reads_not_wanted`; `not_wanted_is_only_where_bowerbird_looks_for_nothing`; `a_grab_of_an_episode_not_yet_listed_under_a_want_taking_later_ones_reads_not_listed`; `not_listed_is_only_where_the_scope_takes_the_episode_once_listed`; `a_regrab_and_an_upgrade_on_their_side_compare_by_the_latest_choices`; `a_season_choice_beside_single_episodes_is_a_row_each`; `a_grab_a_feed_turned_down_reads_ruled_out_with_release_explains_answer`; `a_feed_reject_todays_rules_take_has_no_reason_and_a_pack_is_one_row`; `a_feed_reject_in_the_films_own_language_is_not_explained_as_a_dub`; `a_feed_reject_in_the_films_second_own_language_is_not_explained_as_a_dub`; `outcome_and_since_leave_rows_out`; `with_no_connection_stored_every_row_is_bowerbirds_alone`; `named_says_what_numbers_each_name_carries_and_whether_it_is_another_episode`; `named_is_absent_for_a_film`; `a_differed_row_lists_exactly_what_differs`; `an_hdr_choice_beside_their_sdr_grab_differs_by_hdr`; `a_bowerbird_choice_says_what_it_replaces`; `one_jobs_pack_rows_read_one_kind_that_agrees_with_its_comparison`; `a_held_file_with_no_comparison_reads_no_kind`; `a_comparison_covers_the_episodes_its_runs_name`; `an_incomplete_held_file_reads_incomplete_and_a_choice_over_it_reads_missing`; `ui/scripts/compare.test.ts`
  - Code: `Poller::begin`, `compare_record::compared_from`; `Engine::follows_releases`, `first_searches` (`bowerbird-engine/src/task.rs`); `compare_list` (`bowerbird-compare/src/compare_list.rs`); `differs`, `same_tracker` (`bowerbird-compare/src/compare_list.rs`); `Part` (`ui/src/pages/Compare.tsx`)
- **5.13** Switch to Active is the page that leaves Shadow in the web UI. Compare and Settings > Advanced open it, and so does setup's last step once it has ended setup. The one other way is Skip on setup's Import step (8.12), before a Radarr or Sonarr was given. In Active its address opens the Library.

  The page lists every film and show with files that do not meet its profile. A file does not meet it when a release of the best level's quality and size would replace it (2.1), with language and tracker left out. No tracker is asked. A locked film or show is not listed.

  Each film or show is one row: its quality and size, the quality and size its profile asks for, and the profile. The asked value it falls short of is marked: the quality, or the size when the quality is right. A show's sizes add up only the files that do not meet the profile. Where a file's resolution is not known, the row shows why in its place, such as Unreadable or Disc image (8.1). Another profile picked in a row is saved at once. The row is judged again and leaves the list when it now meets its profile.

  The page says how many of all films and shows with files do not meet their profile. It also says for how many films and shows something missing starts downloading, which are those with a waiting choice. Every number on the page counts films and shows, never files or episodes.

  Three buttons switch to Active, and each says what happens to the files listed. What is missing downloads after each of them.
  - Queue up upgrades: one search for each film or show listed, in the order of the list. They start 2 hours and 24 minutes apart, so ten a day. Each waits on the list of Tasks (8.43). One whose film or show was locked or removed since does nothing.
  - Lock in current quality: locks each film and show listed, a show as a whole. While a download of one of them is moving into the library (5.15), it locks none and names that one.
  - Skip upgrades: starts nothing. A better release that comes up later still replaces a file.

  A switch covers the page with Switching to Active until Bowerbird has restarted and the Library is ready, and then shows the Library (8.12). A refused switch covers nothing, and the refusal stands under its button.

  All three drop the waiting choices over the files listed. Lock and Skip also drop every other choice that would replace a file, so nothing replaces a file at the start of Active. When every file meets its profile, one button Switch to Active stands in place of the three. Continue in Shadow opens the Library and changes nothing.

  Agents read the same list with `shadow_plan`. They make the same choice with `shadow_leave`, then save the mode.
  - Tests: `the_mode_is_asked_only_where_listed`; `a_file_is_listed_exactly_when_a_release_at_the_target_replaces_it`, `at_target_says_whether_quality_or_size_falls_short` (`crates/bowerbird-profiles/src/compiled_profile.rs`); `the_plan_lists_each_title_with_files_its_profile_would_replace`, `queue_lock_and_skip_leave_active_the_missing_and_their_own_share_of_the_upgrades`, `queued_upgrades_are_searched_ten_a_day`, `lock_changes_nothing_while_a_title_listed_is_moving_in` (`crates/bowerbird-engine/tests/shadow_leave.rs`); `ui/scripts/switch-active.test.ts`
  - Code: `ui/src/pages/SwitchToActive.tsx`, `ui/src/switch-active.ts`, `openLibraryBehind` (`ui/src/blackout.tsx`); `shadow_plan`, `shadow_leave` (`bowerbird-engine/src/shadow_plan.rs`); `CompiledProfile::at_target` (`bowerbird-profiles/src/compiled_profile.rs`); `drop_shadow_upgrades` (`bowerbird-engine/src/job.rs`); `queue_spaced` (`bowerbird-engine/src/task.rs`)
- **5.14** Bowerbird unpacks RAR and zip archives where they seed. It never copies or changes the archives. It writes the video once and then moves it into the library.

  It unpacks, checks and moves one download at a time, and the next one waits its turn. Meanwhile the other downloads keep downloading and searching.

  Unpacking needs free space for what it writes, and as much again to spare, up to 1 GiB. With less, the job says "No room on Media path films: needs 20 GB, has 12 GB", the download stays, and the media path's Full Warning opens. It is unpacked once there is room (5.49). RAR files over 4 GiB and compressed RAR sets are unpacked too.

  An archive that claims to hold more than ten times its own size, and more than 16 MiB, is not unpacked. Neither is a 7z archive or one with a password. Each counts as one that cannot be read. An archive that cannot be read refuses the release only if it may hold a wanted video. For example, a damaged subtitle archive beside a good video is left alone, and the job says so in one line. A video that is empty after unpacking is refused as a failed unpack.

  Each finished download reads Moving… until it is placed, also while it waits its turn. Nothing can cancel it (5.15).
  - Tests: `another_job_moves_on_or_is_canceled_while_one_unpacks`; `a_cancel_mid_unpack_waits_for_it_and_places_nothing`; `a_cancel_after_the_film_is_placed_records_it`
- **5.15** You can cancel a download Bowerbird added until it finishes. You can also cancel one still Queued, which the download client does not have yet. Cancel is on the Downloads page, on the job in Activity, and on the film's or show's page. A download that is seeding, or that Bowerbird did not add, has no Cancel.

  Once the download client has all of it, the download reads Moving… on every page until its files are in the library, and it has no Cancel. Until then, Bowerbird refuses anything that would stop it, with one reason:
  - canceling the request, or unchecking its season
  - turning Locked on, when the download is a better file for one you hold
  - picking another release in its place
  - removing the film or show.

  A download that finishes just after you cancel it is placed.

  When the move fails, Moving… ends. A refused release gives way to the next best. After any other fault, the film or episode reads Missing, or keeps the file it had, until a feed or a later search brings a release (5.8).

  When no media path takes the film or show, nothing moves. The film or show then reads No place, and the download can still be canceled. The same goes while its media path is not loaded (8.4), and it then reads Not loaded.

  The confirm names the tracker and how much came down so far. It also says when the cancel is likely a hit and run (5.47). It offers two choices. Cancel and remove stops the download and removes it from the download client with its files (5.1). The exception is a download that another job or seeding rule still holds. Choose another opens Choose and stops nothing: the download goes on until you save another release in its place (1.24).

  Nothing in the library is touched, so a held file stays as it was.

  Nothing takes the download's place at once. The release is blocked for that film or show: Bowerbird never chooses it again, from a feed or from any search. Choose still lists it. It reads Blocked there, with the reason `canceled · download stopped by hand`. You and your agents can still pick it (4.8). It is also in the Refused list, where Forget lets Bowerbird choose it again (7.11). A release you had picked no longer counts as your pick.

  Picking another release over a running download blocks the old one in the same way (1.24). These block nothing:
  - Bowerbird stops a download for a better release (3.3).
  - You cancel the request (1.5), or uncheck a season.

  The job then reads Canceled, not Failed, in Activity and in the film's or show's history, and names who canceled. The request's last search reads Canceled too, on the film's page. Agents get `canceled` as `outcome` on both, and the metric of ended jobs counts it as canceled.
  - Tests: `a_pick_not_in_the_client_yet_can_be_canceled_or_replaced` (`crates/bowerbird-engine/tests/held_picks.rs`); `a_canceled_download_is_removed_and_its_release_blocked`, `a_download_that_completes_is_placed_whether_its_cancel_came_before_or_after` (`crates/bowerbird-engine/tests/download_faults.rs`); `a_download_is_canceled_with_its_season_until_it_moves_into_the_library` (`crates/bowerbird-engine/tests/title_update.rs`); `a_finished_download_no_media_path_takes_reads_no_place_and_can_be_canceled` (`crates/bowerbird-engine/tests/no_media_path.rs`); `a_canceled_downloads_release_is_taken_again_only_by_a_pick_or_once_forgotten`, `a_canceled_pick_goes_on_to_best_release`, `a_canceled_upgrade_keeps_the_held_file_and_is_not_taken_again` (`crates/bowerbird-engine/tests/picks.rs`); `only_a_blocked_release_is_refused_for_every_part` (`crates/bowerbird-engine/src/refusal.rs`); `a_pick_that_ends_unplaced_leaves_the_held_file_as_it_was` (`crates/bowerbird-engine/tests/held_picks.rs`); `a_download_cancel_reads_back_and_an_older_record_has_none`; `a_part_stored_without_picked_reads_as_not_picked`; `every_reader_gives_a_canceled_download_s_job_one_outcome` (`crates/bowerbird-engine/tests/readers_agree.rs`); `a_jobs_outcome_is_one_word` (`crates/bowerbird-wants/src/want.rs`); `ui/scripts/words.test.ts`
  - Code: `want::moving`, `want::refuse_to_stop_moving` (`bowerbird-wants/src/want.rs`), `job::ask_cancel` (`bowerbird-engine/src/job.rs`), `Engine::cancel_download` (`bowerbird-engine/src/engine.rs`), `ui/src/cancel-download.tsx`; `want::ended_outcome` (`bowerbird-wants/src/want.rs`), `canceled` (`bowerbird-engine/src/operations.rs`), `jobWord` and `canceledByLabel` (`ui/src/words.ts`), `ui/src/job-story.tsx`
- **5.17** A film in numbered pieces is checked as one video. The number can be in the file names (cd1, cd2) or in the folders (CD1, CD2). Where a name carries two numbers, as in a Part 2 film on two discs, the piece number is the one that differs between the files.
  - The film is placed, with every piece, only when it is clearly one film cut in pieces (8.9).
  - The pieces together must run at least half the film's listed time.
  - The release is refused when Bowerbird cannot check a piece, or cannot tell which number marks the pieces.
  - If one piece cannot be placed, none is recorded, and a file already held stays.

  An episode in numbered pieces is refused with its whole release, because the library never joins an episode's pieces.

  A lone video marked as one disc (cd1, Disc 2, dvd1) is refused, unless it runs at least three quarters of the listed time. So a two-disc edition with the whole film on Disc 1 is placed. With no listed time, it is refused. For a film, the mark can also be on its folder. The setting `matching.refuse_one_disc_of_a_set` turns this check off.

  A lone video marked `part1` is placed. So is an episode in a box set's disc folder.
  - Tests: `a_film_on_two_discs_is_placed_as_both_pieces`; `an_episode_in_pieces_or_on_one_disc_of_several_is_refused`; `whole_episodes_with_a_part_or_a_disc_in_their_name_are_placed`; `numbered_videos_not_certainly_the_whole_film_are_refused`; `a_whole_film_alone_or_beside_another_video_is_placed_alone`; `an_upgrade_in_pieces_replaces_the_held_file_only_with_both`; `a_part_2_film_on_two_discs_is_placed_as_both_pieces` (`crates/bowerbird-engine/tests/pieces.rs`); `a_disc_mark_is_cd_disc_or_dvd_with_a_number`; `placed_pieces_join_again_as_they_were_joined`; `what_a_switch_refuses_is_placed_with_it_off`
  - Code: `film_matcher::largest_or_pieces`, `bowerbird_library::lone_piece`, `bowerbird_library::runs_whole`, `episode_matcher::match_files`, `naming::piece_path`, `job::apply`
- **5.18** In Shadow, where only Sonarr or Radarr grabbed, Bowerbird's side on Compare says why it took nothing:
  - Not wanted: Bowerbird looks for nothing there. There is no request, it is canceled, or it leaves the episode out. Or Bowerbird already held a file at their grab and wanted nothing better. A film or show that came in after their grab, with the file it brought, never reads Not wanted.
  - Not matched: the request still waits for its film or show to be identified.
  - Not listed: Bowerbird does not list the episode yet, and the request takes it once it does. This also covers a show Bowerbird had at their grab, when it listed the episode only later.
  - Refused: Bowerbird refused that release before.
  - Ruled out: a search or a feed showed the release and Bowerbird turned it down. For a feed, the reason is judged again by today's rules. It is left out when today's rules would take the release.
  - Choosing: Bowerbird is still choosing.
  - Not seen: Bowerbird never saw a release with that name.

  A Not seen row also shows what Bowerbird thinks of their release. Bowerbird judges the name now, with no tracker, against the file it held at their grab. The size is the grab's, or else that of the files it imported. The verdict is one of these:
  - Takes: the release meets a level and is better than that file.
  - Turned down: a rule, the levels or that file turn it down, and the verdict names which.
  - Other Title: the name reads to another film or show.
  - Other episode: the name gives none of the row's episodes.
  - Size unknown: the levels have a size range, and the release's size per hour is not known. This is not a refusal by level.
  - Tests: `a_film_that_came_with_the_grabbed_file_never_reads_not_wanted`; `a_not_seen_grab_carries_bowerbirds_verdict`; `a_held_two_episode_file_is_measured_as_decide_measures_it`; `a_pack_grabbed_over_two_held_episodes_reads_one_judged_row`; `a_not_seen_row_with_no_profile_has_a_null_verdict`; `a_pack_grab_of_unknown_size_is_measured_by_the_files_it_imported`; `a_grab_of_unknown_size_with_no_import_reads_size_unknown`; `a_not_seen_grab_naming_no_year_is_turned_down_for_two_same_named_films`; `ui/scripts/compare.test.ts`; `compare_list_pages_through_thousands_of_judged_rows`; `an_episode_listed_after_their_grab_reads_not_listed`; `an_id_tells_when_it_was_made`
  - Code: `verdict`, `judge_unseen`, `Unseen::size` (`bowerbird-compare/src/compare_list.rs`); `bowerbird_profiles::judge`; `bowerbird_engine::held_measured`; `judge_unseen` (`bowerbird-compare/src/compare_list.rs`); `ui/src/pages/Compare.tsx`; `listed_after` (`bowerbird-compare/src/compare_list.rs`); `made_at` (`bowerbird-core/src/id.rs`)
- **5.21** In Shadow, Compare's other side says why Sonarr or Radarr did what it did.

  A grab of theirs gives its quality and indexer, and what found it: Feed, Search, Pick or Push. It gives its score when that is not 0.

  Where only Bowerbird chose, their side says why they chose nothing:
  - Cutoff met or Cutoff not met: whether their file meets their quality cutoff.
  - No file: they hold none.
  - Not read: Bowerbird has not finished its first full read of their files, or cannot match their file by its ids.
  - Not connected: no Sonarr is stored for shows, or no Radarr for films.

  Bowerbird reads their files every hour. A file they deleted reads No file after the next full read.
  - Tests: `the_hourly_import_keeps_each_files_cutoff_and_a_whole_read_drops_a_file_gone` (`crates/bowerbird-compare/tests/poller.rs`); `shows_map_to_scopes_and_files`; `a_first_poll_keeps_every_record_once_and_a_second_keeps_no_duplicate` (`crates/bowerbird-compare/tests/poller.rs`); `ui/scripts/compare.test.ts`
  - Code: `their_nothing::of` (`bowerbird-compare/src/their_nothing.rs`), `FileCutoff`; `GrabbedFrom` (`bowerbird-compare/src/compare_record.rs`); `theirWhy` (`ui/src/compare.ts`)
- **5.25** In Shadow, Compare searches once for a film, episode or season pack they grabbed and Bowerbird made no choice for. It does so only when all of these hold:
  - They grabbed it after Compare started for that app (5.12), and within the last day.
  - Bowerbird holds a file for it now. One it still looks for is left to Bowerbird's own search.
  - Bowerbird made no choice for it in the day before their grab, or since.
  - At their grab, Bowerbird held no file for it, or wanted a better one.

  The search asks each tracker used for that film or show once, within its limits, as Choose does. It judges against the file held at their grab.

  The release Best would take becomes Bowerbird's line and reads Would take. The row then reads Matched or Differed. If Bowerbird itself chose that release, its own choice shows instead.

  When the search would take nothing, Bowerbird's side stays empty and says why:
  - Ruled out, with the reason, when a tracker listed their release.
  - Not seen, when every tracker answered and none listed it.
  - Otherwise the row keeps the reason it had, because a tracker did not answer.
  - Tests: `a_film_added_and_grabbed_there_reads_both_choices_after_one_poll`; `a_grab_from_before_compare_began_costs_no_tracker_call`; `a_grab_of_a_film_bowerbird_still_looks_for_costs_no_tracker_call`; `a_search_that_lists_their_release_judges_it` (`crates/bowerbird-compare/tests/searches.rs`); `a_list_held_at_a_time_before_the_file_judges_as_none_was_held` (`crates/bowerbird-engine/tests/held_picks.rs`); `every_kept_compare_search_decodes`; `a_search_that_takes_nothing_says_why`; `a_search_no_tracker_answered_does_not_read_not_seen`; `a_film_added_and_grabbed_there_reads_both_choices_after_one_poll` (`crates/bowerbird-compare/tests/searches.rs`)
  - Code: `compare_search::due` (`bowerbird-compare/src/compare_search.rs`); `Poller::search`; `Engine::list_releases_held_at` (`bowerbird-engine/src/pick.rs`); `CompareSearch::of` (`bowerbird-compare/src/compare_search.rs`), `Joined::searched_none` (`compare_list.rs`)
- **5.29** In Shadow, the web UI's header reads Shadow beside the name and shows Compare in place of Activity. Shadow there is a link to Compare, except during setup, which shuts the other pages. In Active there is no Compare page.

  Compare has a row per film or episode, with three columns: the film or show, their side, and Bowerbird's side. On a narrow screen the three stack in that order. Each side says what it chose and why, or that it chose nothing and why, with no click. A choice and a grab within an hour of each other sit on one line.

  Bowerbird's choice shows its level, its size and its comparison with the held file (4.54). Where Bowerbird chose nothing, its side shows the file held at their grab. On a Differed row only the parts that differ are marked, on the latest choice of each side (5.12).

  Where both sides chose, the row says which side chose first and by how much, like Bowerbird 38 mins. When Bowerbird has a job behind its choice, or behind its reason for choosing nothing, the row opens to that job's steps.

  You can filter the rows by All, Matched or Differed, each with its count. There is no other filter. The rows go back a week.

  With neither Sonarr nor Radarr connected and no row to show, the page says so and links to Settings > Connections.

  The page follows new choices as they come and reads again after each poll of Sonarr and Radarr. For each of the two that is stored, it says when its history was last read, like `Sonarr read 4 mins ago`. One not read for over two polls reads Late, on an open page too. A poll that fails keeps the times of the last one that answered.
  - Tests: `ui/scripts/compare.test.ts`; `every_poll_nudges_whether_it_keeps_records_keeps_none_or_fails`; `compare_list_serves_how_far_each_source_is_read_and_which_is_late`; `a_source_that_never_answered_is_late_from_its_first_poll`
  - Waits on #14: a local run, by hand
  - Code: `ui/src/pages/Compare.tsx`; `comparedLines` (`ui/src/compare.ts`)
- **5.30** The header has a Downloads entry. Its page lists the downloads in the download client under Bowerbird's category. Its head names the client, and the name links to the client's settings.

  Settings > Downloads holds those settings, and it lists no download.

  When the download client does not work, the head of the Downloads page gives the reason in red beside the name, such as Unauthorized for a wrong password. While the download client answers, only its name stands there. Settings beside it opens Settings > Downloads. On Settings > Downloads, the reason beside Connect is in the same words.

  When you save a download client setting, its password or its API key, Bowerbird checks it at once. A warning about it follows within seconds.
  - Tests: `a_saved_client_setting_wakes_the_worker` (`crates/bowerbird-engine/src/engine.rs`)
  - Waits on #14: a local run, by hand
  - Code: `Downloads`, `ClientPill`, `ClientConnect`, `clientAsked` (`ui/src/pages/Downloads.tsx`); `whyWords` (`ui/src/connect-button.tsx`); the header in `ui/src/App.tsx`; `CLIENT_STATE_WORDS` (`ui/src/words.ts`); `wakes_worker`
- **5.31** A film or show with files on disk keeps getting its files where they are. A new one goes to the media path you picked for it. With no pick, it goes to the first media path, from top to bottom, that takes its kind and whose tags it has.

  A media path takes films, shows or both, and has one list of tags for all it takes. An entry of that list is one tag, or several that a film or show must all have. One entry that matches is enough.

  The last media path that takes films also takes every film that matched no tag above it. The last that takes shows does the same for shows. So it needs no tags, and its own tags still count in its place in the order. Which one is last is all that decides this: there is no setting for it. When the last one is removed or moved up, the next last one takes over, and no media path's tags change.

  Any other media path that takes films or shows needs at least one tag. While one has none, every save of the media paths is refused, on the page and through an agent alike. Written into the settings file by hand, it takes every film or show of its kind that reaches it.

  A save that adds or edits a media path that takes neither films nor shows is refused too. One from an older build stays, and until it is edited it takes only what you pick or move there.

  A media path that starts to take films or shows goes just above the last one that takes them. So that one still takes the rest. You can move it. The only media path takes both.

  A library an older build saved, with rules for each kind and two named defaults, is read as this one list. Each named default goes last. When their order cannot hold both, the default for films is last and takes the rest of both kinds. A media path whose rules for films and for shows named different tags takes both kinds by all of them. Its file changes at the next save.
  - Tests: `a_title_goes_to_the_first_media_path_whose_tags_it_has`; `the_last_media_path_of_a_kind_takes_what_no_tags_do`; `a_media_path_with_no_tags_above_the_last_of_its_kind_takes_every_title_of_it`; `the_last_media_path_that_takes_a_kind_is_its_default`; `the_only_media_path_takes_films_and_shows_and_keeps_its_tags`; `the_rules_and_defaults_of_an_older_build_become_one_list_of_tags_and_the_order`; `a_save_refuses_a_media_path_with_no_kind_or_with_no_tag_above_the_last_of_its_kind`, `a_media_path_keeps_its_tags_as_it_becomes_and_loses_a_default` (`crates/bowerbird/src/onboarding_steps.rs`); `ui/scripts/placement-rules.test.ts`; `three_media_paths_place_as_before`; `once_a_media_path_takes_films_a_waiting_film_is_searched_and_its_warning_closes`; `a_media_path_added_above_the_last_stays_above_it` (`crates/bowerbird-settings/src/config/merge.rs`)
  - Code: `Library::settle`, `Library::default_for`, `Library::tags_for` (`crates/bowerbird-core/src/library.rs`); `takes_nothing` (`crates/bowerbird-library/src/media_path_choice.rs`); `put` (`ui/src/placement-rules.ts`)
- **5.32** A running download reads one word on every page:
  - Queued: it waits in the download client's queue.
  - Not started: no data has come for 10 minutes since it began.
  - Stalled: some data came, but none for the last 10 minutes, or too little for so long that it is stuck (5.2).
  - Paused or Error: what the download client says of it. Resume a paused one in the download client.
  - Moving…: the download client has all of it, and its files are on their way into the library (5.15).
  - Downloading: none of the others.
  - Stopping: it is about to leave the download client. A download that another running job still uses does not read Stopping, nor does one that no running job uses.

  A request reads the word of its own download, and changes as soon as any page sees the new word. This also holds for a done request with an upgrade running, and for one whose held file a scan finds incomplete. A download in Error changes only its own request. Counts use the same words.

  The download client's own word is never shown as the state. It is behind the download's question mark, but for an error, which is said in words.

  For a Stalled or Not started download, the page says why in words when the download client knows. That is its tracker's error, like Host is unreachable, or that the tracker reports no seeders. Bowerbird asks for the reason each time it checks that download, not when a page opens. While the download client does not answer, the last reason stays. The tracker's address never leaves the download client.
  - Tests: `a_stuck_download_counts_under_its_stuck_word_not_downloading`; `a_paused_or_failed_download_counts_under_its_word_not_downloading`; `a_downloads_want_and_parts_read_its_word_as_download_list_serves_it`, `one_download_in_error_leaves_every_other_job_and_want_alone` (`crates/bowerbird-engine/tests/download_faults.rs`); `a_films_one_want_lives_from_not_matched_to_done_and_back_on_one_id` (`crates/bowerbird-engine/tests/want_life.rs`), `a_done_wants_upgrade_shows_its_working_word_and_it_stays_done` (`crates/bowerbird-core/src/want.rs`); `a_want_whose_held_file_is_incomplete_reads_its_running_upgrades_download_word` (`crates/bowerbird-engine/tests/too_short.rs`); `a_download_reads_one_word_in_title_read_title_list_wanted_and_download_list` (`crates/bowerbird-engine/tests/downloads.rs`); `ui/scripts/words.test.ts`; `ui/scripts/live-downloads.test.ts`; `a_download_reads_stuck_only_after_ten_minutes_without_a_byte` (`crates/bowerbird-engine/src/stall.rs`); `a_download_another_job_still_holds_does_not_read_stopping`; `a_cancel_drops_progress_no_running_job_holds`; `a_stuck_download_serves_the_clients_why_asked_once_a_poll` (`crates/bowerbird-engine/tests/download_faults.rs`); `a_stuck_download_says_its_trackers_error` (`crates/bowerbird-indexers/tests/qbittorrent_flow.rs`); `a_failing_tracker_says_why`, `a_working_tracker_says_only_that_no_one_seeds` (`crates/bowerbird-indexers/src/qbittorrent/torrent.rs`)
  - Code: `WantProgress::of`, `PartActivity::new` (`bowerbird-core/src/want.rs`); `set_part_state`, `set_download` (`bowerbird-wants/src/want.rs`); `by_season` (`bowerbird-wants/src/operations.rs`); `Warning::client_down` (`bowerbird-core/src/warning.rs`); `running_upgrades` (`bowerbird-wants/src/want.rs`); `DownloadSummary::stuck`; `downloadWord`, `downloadsLabel`, `jobWord` (`ui/src/words.ts`); `ClientWord` (`ui/src/common.tsx`); `wordChanged` (`ui/src/live-downloads.ts`); `Engine::keep_states` (`crates/bowerbird-engine/src/live_progress.rs`); `held_by` (`crates/bowerbird-engine/src/operations.rs`); `want::set_stopping`; `DownloadClient::why_stuck`; `Engine::why_stuck`, `keep_progress` (`crates/bowerbird-engine/src/engine.rs`); `why_stuck` (`crates/bowerbird-indexers/src/qbittorrent/torrent.rs`, `crates/bowerbird-indexers/src/transmission/torrent.rs`); `clientSays` (`ui/src/words.ts`)
- **5.35** Media paths, in Settings > Storage, is a table in the order of 5.31. Each row has its number, its name, its folder, its download folder and its tags. One without a download folder has the red edge of a row in error, and says Required there. A film glyph, a show glyph or both stand before the name and say what it takes.
  - A `+` joins tags that are needed together. A row shows as many entries as fit on one line, then how many more. Those are in the tip of that count. A first entry too long for the line is cut, and its tip has all of it. Where the line has no room for a cut one, it says only how many tags there are, and the tip has them.
  - Any stands after the tags of the last media path for films and of the last for shows. When it is last for only one of the two kinds it takes, that kind's glyph stands before Any.
  - ↑ and ↓ move a row past the one above or below it, whatever the two take. Only ↑ on the first row and ↓ on the last are off.
  - A move that takes a media path without tags out of the last place opens its editor, which asks for a tag. Save saves both. Cancel leaves the order as it was.
  - Where no two media paths share a kind, order decides nothing. Then there are no numbers and no arrows. A media path that is the only one, and takes everything, shows no glyphs and no tags.
  - The question mark beside Media paths says how the order works. It is there only with the numbers.

  The editor starts with two switches, Films and Shows. One that no other media path takes stays on. Tags is one line: a chip for each entry, and Add Tag. It shows while another media path shares a kind with this one, or while it has tags. Enter, or leaving the box, adds the tag typed. Tags typed with a comma between them are one entry that needs them all. Save waits until a switch is on, and until there is a tag where 5.31 needs one.

  An agent makes the same changes with `settings_save`, by the order of `media_paths` and each one's `films`, `shows` and `tags`.

  A row that cannot be used as it stands has a red edge, with the reason in red in the cell it is about: no tag, neither kind, or a folder that is not there. A media path that is not loaded (8.4) reads Media path not loaded. One whose scan is refused for another cause reads Scan refused. The cause stands beside it in words. One Bowerbird cannot write to (5.6), or whose check failed, says so after its path.
  - Tests: `the_two_defaults_an_older_build_stored_load_as_the_last_and_are_gone_at_the_next_save` (`crates/bowerbird/src/settings_save.rs`); `a_default_behind_earlier_rules_takes_what_no_rule_takes`; `explain_traces_a_held_film_down_the_cards_to_the_default` (`crates/bowerbird-engine/tests/no_media_path.rs`), `ui/scripts/placement-rules.test.ts`, `by_rules_lands_where_choose_puts_a_new_title`
  - Code: `MediaPaths`, `PathTable`, `PathTags`, `MediaPathDialog` (`ui/src/pages/SettingsBlocks.tsx`); `stepPast`, `needsTag`, `lastFor` (`ui/src/placement-rules.ts`); `media_path_choice::by_rules`
- **5.39** A job that is still searching or choosing gives way when you pick a release for the same film or episodes. It then reads Taken over, not Canceled, in Activity and in the film's or show's history. It names who picked and the release that took over. When another job's season pack took over instead, it names that pack. No page and no agent answer gives a job's id as the reason.
  - Tests: `a_pick_takes_over_a_choosing_job_and_names_who_picked` (`crates/bowerbird-engine/tests/choosing.rs`)
  - Code: `take_from` (`bowerbird-engine/src/job.rs`), `taken_over` (`bowerbird-engine/src/operations.rs`), `jobWord`, `takenOverLabel` and `jobReleaseName` (`ui/src/words.ts`)
- **5.40** Bowerbird judges a downloaded video by its audio tracks, not by its release's name. It refuses the video in two cases:
  - `no_audio`: the video has no audio track, or every audio track is commentary. A track is commentary when the file marks it so or its name says so. The reason reads `no_audio · no audio track` or `no_audio · 1 audio, all commentary`.
  - `wrong_language`: every audio track states a language Bowerbird knows, and you take none of them (4.12). The reason names both, like `wrong_language · Hungarian audio · takes English`.

  One good track is enough. A film with a commentary track beside its own audio is placed, and so is a video with one language you take among several.

  A track that states no language decides nothing, and the language read from the name stands. If the original language of a film or show is not known, nothing is refused for language while you take `original`.

  A refusal changes nothing on disk, and Bowerbird takes the next release. The refused download follows its tracker's seeding rule (5.8). In a season pack every file is checked, and one refused episode refuses the whole pack.

  Both checks also apply to a first download and are always on. A release you pick is placed anyway (4.8).
  - Tests: `a_download_heard_only_in_an_unwanted_language_is_refused_and_another_taken`, `a_download_with_a_wanted_or_unstated_track_among_several_is_kept`, `a_picked_download_heard_only_in_an_unwanted_language_is_placed`, `a_pack_with_one_episode_heard_in_an_unwanted_language_is_refused_whole` (`crates/bowerbird-engine/tests/heard_languages.rs`); `heard_audio_takes_none_only_with_no_track_taken`, `taken_reads_original_as_the_titles_own_where_known` (`crates/bowerbird-core/src/language.rs`); `a_file_with_no_audio_but_commentary_is_refused`, `a_running_time_near_the_listed_one_or_a_longer_cut_with_film_audio_is_placed`, `a_picked_file_of_another_length_or_with_only_commentary_is_placed` (`crates/bowerbird-engine/tests/replace_checks.rs`); `no_audio_refuses_silence_and_commentary_alone` (`crates/bowerbird-engine/src/verify.rs`)
  - Code: `wrong_language`, `Engine::place` (`bowerbird-engine/src/engine.rs`); `Languages::takes_none_of`, `Languages::taken`, `language::heard` (`bowerbird-core/src/language.rs`); `RefusalCause::WrongLanguage`; `verify::no_audio` (`bowerbird-engine/src/verify.rs`); `matching_refusal`, `Engine::place` (`bowerbird-engine/src/engine.rs`); `MatchingSettings`; `RefusalCause::NoAudio`
- **5.42** Before a downloaded file replaces a held file of the same film or episode, Bowerbird compares their running times. It reads both times from the files themselves.

  The new file is refused when it is more than 40% off the held file and also more than 40% off the listed time. Two times are 40% off when the longer is 40% longer than the shorter.
  - With no listed time, the held file alone decides.
  - If either file's running time could not be read, nothing is refused.
  - The listed time counts so that a broken held file can still be replaced.

  For example, a 95-minute "Quill and Lantern" may not replace the 60-minute "Nora Quill: Paper Harbor". The reason reads `other_length · held 58 mins 45 secs · new 1 hr 35 mins · listed 1 hr`.

  The held file stays as it was, and Bowerbird takes the next release. A release you pick is placed anyway (4.8). The setting `matching.refuse_replacement_of_other_length` turns this check off. It is on by default.
  - Tests: `paper_harbor_replaced_by_a_95_minute_film_is_refused_and_the_next_tried`, `a_running_time_near_the_listed_one_or_a_longer_cut_with_film_audio_is_placed`, `what_a_switch_refuses_is_placed_with_it_off`, `a_picked_file_of_another_length_or_with_only_commentary_is_placed` (`crates/bowerbird-engine/tests/replace_checks.rs`); `the_replacement_cases` (`crates/bowerbird-engine/src/verify.rs`)
  - Code: `verify::other_length`, `OTHER_LENGTH_PERCENT` (`bowerbird-engine/src/verify.rs`); `matching_refusal`, `Lengths`, `Engine::place` (`bowerbird-engine/src/engine.rs`); `MatchingSettings`; `RefusalCause::OtherLength`
- **5.44** A release refused after download for `wrong_language`, `other_length`, `no_audio` or `sample` shows its reason first, in one line of words. For example, "Too short: runs 1 min, shortest 20 mins". The API and MCP give the constant, as `sample · runs 1 min · shortest 20 mins`.

  Under it, a table shows the held file against the downloaded video (4.54). The rows are running time, audio tracks, resolution and size per hour, as read from each file. The row that decided is marked: audio for `wrong_language` and `no_audio`, running time for `other_length` and `sample`. Beside a held file, a row that reads the same for both is left out, unless it decided. With no held file, the downloaded video stands alone.

  The job and the request's Refused list show the same.

  A `below_claim` refusal shows only its line, such as "Lower Level: claimed Priority 1, 2160p, measured Priority 2, 1080p". The level the release claimed decided it, and neither file shows that. A refusal stored before the table existed also shows only its line.
  - Tests: `paper_harbor_replaced_by_a_95_minute_film_is_refused_and_the_next_tried`, `a_file_with_no_audio_but_commentary_is_refused`, `a_film_in_another_language_is_decided_by_its_audio` (`crates/bowerbird-engine/tests/replace_checks.rs`); `an_avi_sample_is_refused_like_a_matroska_one` (`crates/bowerbird-engine/tests/flow.rs`); `a_file_below_the_level_its_release_claimed_is_refused_and_never_taken_again` (`crates/bowerbird-engine/tests/choosing.rs`)
  - Code: `FileComparison`, `FileFacts` (`bowerbird-core/src/comparison.rs`); `file_compared`, `held_file_facts` (`bowerbird-engine/src/engine.rs`); `StepDetail::FileCompared`; `FileCompared` (`ui/src/comparison.tsx`)
- **5.45** Bowerbird keeps where each placed file came from for good, even after its job is deleted:
  - the release's name exactly as the tracker listed it, and the torrent's own name when it differs
  - the tracker, its own id for the release, and its page for the release, never the download link
  - the size the tracker listed
  - the release's info hash, or the torrent's hash from the download client when the tracker gives none
  - when it was grabbed.

  A film's page shows the release's name beside the file's facts. An episode's shows behind the mark on its row. A file placed before Bowerbird kept these facts works without them.
  - Tests: `a_placed_file_keeps_where_it_came_from_after_its_job_is_pruned`, `a_placed_file_takes_its_info_hash_from_the_client_when_the_tracker_gave_none` (`crates/bowerbird-engine/src/job.rs`); `a_media_file_stored_without_not_found_decodes` (`crates/bowerbird-library/src/media_file.rs`)
  - Code: `media_file::Origin`, `record_placed` (`bowerbird-library/src/media_file.rs`); `JobRecord::grabbed_at` (`bowerbird-engine/src/job.rs`); `Origin` (`ui/src/title-side.tsx`)

- **5.47** Some trackers count a download you stop as a hit and run. So a tracker can set the share from which a download must finish, as `hit_and_run_threshold` on its page. A tracker that leaves it empty uses the share on its Adapter's page. When both are empty, Bowerbird may cancel any download.

  The share is of the whole torrent, with the files Bowerbird does not want. So one episode out of a season pack can be almost done and still be under it.

  The share binds only what Bowerbird does by itself. A search or a feed can find a better release than the one downloading (3.3), a profile change can rule the download out (2.13), or it can be stuck (5.2):
  - Under the share, Bowerbird cancels the download.
  - From the share on, the download finishes and goes to the library like any other. Unless it is only stuck, the film or show is marked `search_again`. Agents read the mark in `flags` of `title_read`.

  A film or show also gets this mark when something for it is passed over because its media path is not loaded (8.4).

  Once a day, and no sooner than an hour after Bowerbird starts, by Run now too (3.7), the schedule `search_again` queues one search, a `title.search` Task (8.43), for each marked film and show whose download has ended and whose media path is loaded. The others keep the mark. One that by then wants no better file, such as a Locked one, loses the mark without a search. The mark goes once every tracker asked has answered. When a tracker does not answer, fails or cannot be searched, or when you cancel the Task, the mark stays and the next run queues the search again. A pick, a cancel and a download that fails also remove the mark.

  You and your agents can always stop a download that is not finished (5.15). From the share on, the dialog or the agent's plan first says "Counts as a Hit&Run on" and the tracker's name. It says so when you:
  - cancel the download
  - pick another release in its place
  - uncheck its season
  - cancel the film or show (1.5)
  - turn Locked on while it is a better file for one you hold
  - remove the film or show.
  - Tests: `a_feeds_better_release_replaces_only_a_download_its_tracker_lets_go`, `a_flagged_title_is_searched_once_its_download_is_placed`, `search_again_queues_one_task_a_title_and_a_canceled_one_keeps_the_mark`, `a_flag_stays_until_every_tracker_asked_has_answered`, `the_flags_an_older_build_stored_are_searched_again`, `a_ruled_out_download_past_the_share_finishes`, `a_stuck_download_is_canceled_only_under_the_share`, `stopping_a_download_past_the_share_says_so_first` (`crates/bowerbird-engine/tests/must_finish.rs`); `a_tracker_takes_its_own_share_to_finish_from_else_its_adapters` (`crates/bowerbird-indexers/src/indexers.rs`); `a_share_to_finish_from_is_above_0_and_at_most_100_percent` (`crates/bowerbird-indexers/src/tracker.rs`)
  - Code: `DownloadFigures::is_past` (`bowerbird-core/src/plugin/download_client.rs`); `Engine::must_finish`, `Engine::bettered`, `Engine::finish_first`, `Engine::search_again` (`bowerbird-engine/src/engine.rs`); `HitAndRuns` (`bowerbird-engine/src/hit_and_run.rs`); `Indexers::hit_and_run_threshold` (`bowerbird-indexers/src/indexers.rs`); `want::set_flag` (`bowerbird-wants/src/want.rs`); `HitAndRuns` (`ui/src/hit-and-runs.tsx`)
- **5.48** Bowerbird finds out whether files placed in a media path are copied, so that a file that is still seeding takes its space twice:
  - It writes a file of 1 MiB in the media path's download folder, places it in the media path under a hidden name the way it places any file (5.6), and removes both.
  - It is copied when 5.6 would name it a copy.
  - It does this once for each media path. It does it again only when the media path's folder or the download folder is another one. A media path that is not loaded (8.4) is checked once it is.
  - It checks in Shadow too. Its file is the one thing Shadow writes in a media path.
  - With no download client or no download folder, or when a folder cannot be written, there is no answer, and nothing is said.

  The dialog that adds or edits a media path marks the download folder given there. It turns while the folder is checked. Then it is a check, a cross with the reason when there is no such folder or it overlaps a media path, or an amber mark when files will be copied. Save works all the same when files will be copied. In the table of media paths, in setup and in Settings > Storage, one that is copied into says so in amber beside its download folder.

  A start raises one Warning that names those media paths. It closes when none is copied into any more. Once you dismiss it, it never comes back.
  - Tests: `a_check_answers_with_what_its_file_was_placed_as`, `a_check_removes_a_crashed_ones_files_and_no_other`, `a_folder_that_is_not_there_has_no_answer` (`crates/bowerbird-files/src/placer/copy_check.rs`); `a_media_path_is_checked_again_only_when_a_folder_changes`, `a_start_raises_one_warning_naming_what_is_copied`, `a_dismissed_copy_warning_never_comes_back`, `with_no_client_nothing_is_checked`, `a_media_path_not_there_is_checked_once_it_is`, `a_typed_folder_says_whether_files_would_be_copied` (`crates/bowerbird-engine/tests/copy_checks.rs`); `in_shadow_the_folder_check_does_not_probe_and_leaves_nothing` (`crates/bowerbird-engine/tests/folder_check.rs`); `ui/scripts/folder-mark.test.ts`
  - Code: `FilePlacer::check_copy` (`bowerbird-files/src/placer/copy_check.rs`); `Engine::check_copies` (`bowerbird-engine/src/engine.rs`); `CopyChecks` (`bowerbird-library/src/copy_checks.rs`); `warning::files_copied` (`bowerbird-wants/src/warning.rs`); `useFolderCheck` (`ui/src/folder-check.tsx`), `downloadsAsked` (`ui/src/folder-mark.ts`)

- **5.49** Bowerbird starts a download only when its media path has room for it. What it needs depends on how files get into that media path (5.48):
  - When they are hard links or shared, the size of the release has to be free in the download folder.
  - When they are copied to another filesystem, that size has to be free in the download folder and in the media path.
  - When they are copied on one filesystem, twice that size has to be free there.
  - When Bowerbird does not know yet, it counts them as copied.

  An upgrade needs the same, because the old file goes only after the new one is in place. A release that does not say its size is not checked.

  Room that downloads underway still need does not count as free. That is what is left of each to download, and its whole size again where its files will be copied. So two downloads never count on the same room.

  With too little room, nothing is downloaded. The film or show page and Activity say why in one line, such as "No room on Media path films: needs 20 GB, has 12 GB". The media path's Full Warning opens (5.6).

  Bowerbird looks at the free space every 30 seconds. Once there is room:
  - A download that waited starts.
  - A finished download whose file did not fit, or whose archive had no room to be unpacked, is placed from the download client, for films and episodes alike. No tracker is asked, and nothing is downloaded again. The profile must still allow the release, unless you picked it. If it does not fit after all, Bowerbird waits until more is free.
  - The Warning closes when nothing on that media path waits for room any more.
  - Tests: `room_counts_a_copy_twice_where_the_folders_share_a_disk`, `downloads_underway_claim_room_only_on_their_own_disks` (`crates/bowerbird-engine/src/engine.rs`); `a_release_with_no_room_waits_until_there_is`, `two_downloads_never_count_the_same_room`, `a_kept_download_is_placed_once_its_file_has_room` (`crates/bowerbird-engine/tests/read_only.rs`)
  - Code: `Engine::room_for`, `Engine::follow_room`, `Claims` (`bowerbird-engine/src/engine.rs`); `job::underway`, `job::waiting_for_room`, `job::kept_for_room`, `job::place_again` (`bowerbird-engine/src/job.rs`); `noRoom` (`ui/src/words.ts`)
- **5.50** The form of an automation (5.52) has conditions and actions. It does its actions when its conditions hold for a film or show.
  - A condition tests one fact: film or show, genre, keyword, studio, network, country, original language, show type, status, year, rating, number of votes, a list it is on (1.43), or a tag it has. A form needs all of its conditions, or any one of them, as you choose. A form with no condition holds for every film and show.
  - A fact the source does not give meets only a condition that says "is not".
  - At `title.enumerated` and `season.enumerated` a condition can also test what you hold: whether any of it is wanted, days since the last play, days since added, episodes played, episodes not played, episodes in the Library, total episodes and size. Episodes in the Library and total episodes count Specials, the total also episodes not out yet, and a film counts as one. A season adds whether it is ongoing, which it is until the show has ended or a later season is listed. A film or show adds whether new episodes are wanted. The numbers take "is", "at least" and "at most", the others "is" with yes or no.
  - Plays are known only of what a Jellyfin or a Plex lists (8.44), and days since the last play only when a play has a date. No condition holds on one that is not known. A condition on plays, and a test on a film or show from your library, say "No player connected" while none is, or that its sync is off, with a link to Connections. What was never played has 0 episodes played.
  - A film or show on several lists matches a condition on each of them. One taken off a list still matches it.
  - The actions add tags, remove tags you name, mark for cleanup (5.54), and send a webhook (5.53). The tags to add are ones you type, and facts of the film or show, such as its genre: each of its genres is then a tag. One that would be over 40 characters as a tag (1.30) is not added, and the automation does the rest. A test and the line in Activity about the changed tags name it as not added. A list of tags in a script is read the same way, and a single tag over 40 characters in a script is an error.
  - An action does what it does when it runs, and nothing takes it back. A tag that an automation added stays when the conditions no longer hold, when the automation is changed, turned off or deleted, and when the film or show is matched to another entry.
  - A tag you added or removed on a film or show stays as you left it, whatever an automation says.
  - Changed tags make one line in Activity, and start no search. On the page of a film or show, Why these Tags says of each tag whether an automation or a person gave it.
  - Tests: `a_form_tests_each_fact`, `a_form_holds_by_all_or_any_of_its_conditions`, `a_form_adds_a_fact_as_tags`, `a_fact_too_long_for_a_tag_fails_no_run`, `a_form_is_refused_by_field`, `a_form_tests_what_is_held`, `a_form_is_refused_a_test_that_says_nothing`, `a_tag_an_automation_added_stays_whatever_becomes_of_it`, `a_persons_tags_outlast_an_automation` (`crates/bowerbird-automations/src/tests.rs`); `conditions_on_tags_hold_by_letters_and_digits` (`crates/bowerbird-core/src/condition.rs`); `an_automation_tags_every_title_a_list_holds` (`crates/bowerbird-wants/src/listed.rs`); `a_persons_tags_outlast_a_match_a_refresh_and_a_new_file`, `a_refresh_logs_the_tags_and_poster_it_changed_but_keeps_a_persons_tags` (`crates/bowerbird-wants/src/want.rs`); `a_film_says_what_is_held_and_played`, `a_show_and_its_seasons_say_what_is_held_and_played`, `plays_of_an_older_build_are_not_known` (`crates/bowerbird-wants/src/enumerate.rs`); `ui/scripts/conditions.test.ts`
  - Code: `Condition` (`bowerbird-core/src/condition.rs`); `AutomationForm`, `generate` (`bowerbird-automations/src/`); `Conditions`, `RuleChanges` (`ui/src/rule-fields.tsx`); `WhyTags` (`ui/src/title-tags-why.tsx`)
- **5.51** Downloads from the other trackers can be cross-seeded to a tracker. The section Cross-seeding to this Tracker on its page has `cross_seeding.enabled`, off at first. The tracker may count each one as a full download. Once a download is placed, the same release on that tracker is added to the download client over the files already there. `cross_seeding.match` says how much must be the same: Strict, as at first, or Partial.
  - Bowerbird makes no search for it. It looks at what the trackers answered when the download was searched for, at what the feeds showed in the 14 days before, and at what they bring while it seeds. How long the download takes does not matter.
  - The release must have the same name and about the same size (2.21). Its torrent file is then fetched, which counts toward the tracker's daily limit.
  - Strict: every file name and size must be the same, and Bowerbird reads the files to check every byte. If anything differs, nothing is added. Nothing is downloaded again, and no library file is touched.
  - With either, nothing is added from a torrent file that programs can read in different ways.
  - It is added stopped. The download client checks the files, and Downloads shows it as Checking. With Strict it starts only when all of it is there. If something is missing, as after a restart of the client during the check, the client checks once more. If it is still missing then, or the first check ends in an error, it is removed, and the files stay.
  - Partial also takes a release whose other files differ, such as an nfo or subtitles. The same files still go the Strict way.
    - Each video and archive part must be one the download has, of the same size to the byte. Its name may differ. Other files may differ, be missing or be extra.
    - What is left to download is at most `cross_seeding.max_download`, 100 MB at first. That is the other files, and each piece of the torrent that touches one.
    - Bowerbird checks every other piece against the files it has. One wrong piece, and nothing is added.
    - It then makes a folder for the torrent in `.bowerbird-seed`, in the download folder, and hard links the videos and archive parts into it. Where no hard link can be made, nothing is added, and the job says so.
    - Transmission with its incomplete folder on saves an unfinished torrent there, whatever folder it is given. While that is on, only what Strict takes is added, and the job says to turn it off.
    - rTorrent can be set to move each torrent when its download finishes, as some of its images are. The move fails where a folder of that name is, such as the first download's. While that is on, the same holds. Bowerbird finds the move when it is a command on `event.download.finished`, one of ruTorrent's included, but not inside a script.
    - Once the setting is off, the release is tried again.
    - The torrent is added stopped, in that folder. It starts once the download client's check finds no more missing than was counted. The client then downloads the rest.
    - An edge piece is a piece that holds the end of one file and the start of the next. Where one of the two is missing, the client writes the whole piece, so it also writes that part of the video. The library's file can be a hard link to the same bytes. This is the one thing written into a file you already have. It changes the modified time of that file, and of the library's.
    - It is removed, with its folder, when the check finds more missing twice, when the client reports an error or saves it elsewhere, when it pauses there before it is complete, or when it is not complete 24 hours after its start. The files of the first download stay where they are.
    - When it goes, Bowerbird deletes its folder: the links and the files downloaded for it. If the client moved them, they are deleted where they are now, but never a file of the first download. If its move failed, the empty files it began there go too. The folder stays if another torrent uses it, or if another download client was chosen meanwhile.
  - It seeds as long as its own tracker's rule asks (5.8), from the moment it starts, or with Partial from the moment it is complete.
  - Removing one of the downloads leaves the files while any other torrent in the download client uses them (5.1). They go with the last one. That is for what Bowerbird removes: removing one of the two in the download client with its files breaks the other.
  - The job says what came of it. Downloads names each download's tracker, and says Cross-seed under it.
  - Cancel on Downloads works while one is checked or downloads. It removes the torrent, and with Partial its folder. The files of the first download stay, and that one seeds on. It is not added again.
  - While the download client is down, it waits, and is added once the client is back. When the tracker does not answer, or the client answers with an error or does not add it, it is tried again after 10 minutes, then after twice as long each time, up to a day. New downloads go on meanwhile. The other releases of a tracker that does not answer wait 10 minutes too. A link the tracker refuses is not asked for again.
  - In Shadow none is added. One added before is followed to its end.
  - None is added when the first tracker's rule removes the download as soon as it is placed, or once the film or show is removed from the library.

  Only downloads that finish from now on are seeded this way. A torrent with only v2 hashes, and a magnet, are left out. It works in every download client Bowerbird uses (10.3), but qBittorrent must be 4.4 or later.
  - Tests: `the_same_release_on_another_tracker_seeds_from_the_same_files`; `files_stay_until_the_last_download_that_seeds_them_is_removed`; `files_another_program_seeds_stay_after_the_last_cross_seed`; `a_release_with_other_files_is_never_added`; `a_release_without_every_file_is_never_added`; `a_cross_seed_short_of_a_piece_is_removed_and_its_files_kept`; `a_cross_seed_whole_at_its_second_check_seeds`; `a_cross_seed_waits_for_the_client`; `only_an_enabled_tracker_is_cross_seeded_to`; `a_restart_goes_on_with_a_cross_seed`; `a_feed_s_release_is_cross_seeded`; `a_title_removed_from_the_library_gets_no_new_cross_seed`; `a_release_another_feed_showed_before_the_download_is_cross_seeded`; `a_download_of_days_is_cross_seeded`; `a_cross_seed_the_client_does_not_add_holds_back_nothing_else`; `a_link_that_fails_waits_or_is_left`; `a_tracker_that_does_not_answer_is_asked_once_a_round`; `a_torrent_the_client_already_has_elsewhere_is_left_alone` (`crates/bowerbird-engine/tests/cross_seeds.rs`); `a_release_with_another_nfo_seeds_from_a_folder_of_its_own`, `nothing_is_made_for_a_release_that_is_refused`, `the_very_same_files_need_no_folder`, `where_no_hard_link_can_be_made_nothing_is_added`, `a_failed_partial_cross_seed_goes_with_its_folder`, `a_client_that_saves_it_elsewhere_never_starts_it`, `a_restart_at_any_step_leaves_one_folder`, `a_cut_short_torrent_saved_elsewhere_is_left`, `a_partial_cross_seed_waits_for_the_client`, `a_partial_cross_seed_follows_the_settings`, `only_the_cross_seeds_own_folder_is_ever_deleted`, `no_folder_is_made_in_a_media_path`, `a_folder_something_else_uses_stays`, `another_client_leaves_the_folder_to_the_old_one`, `a_torrent_given_by_hand_gets_no_folder`, `a_client_that_refuses_partial_takes_only_the_very_same_files`, `a_release_the_client_refused_is_tried_again_once_it_does_not`, `a_release_waits_while_the_client_answers_with_an_error`, `a_cross_seed_the_client_moved_goes_from_where_it_is`, `a_failed_move_leaves_nothing_in_the_first_downloads_folder`, `a_canceled_cross_seed_goes_with_its_folder`, `only_an_unfinished_cross_seed_is_canceled` (`crates/bowerbird-engine/tests/partial_cross_seeds.rs`); `every_video_and_archive_is_held_and_the_rest_is_small_enough_to_download`, `a_folder_that_is_there_already_is_never_recorded` (`crates/bowerbird-engine/src/partial.rs`); `cross_seeding_is_strict_until_it_says_partial` (`crates/bowerbird-indexers/src/tracker.rs`); `only_the_pieces_that_touch_a_missing_file_are_left_to_fetch`, `only_the_very_same_bytes_hold_a_torrents_pieces`, `a_torrent_another_reader_could_read_otherwise_is_ambiguous` (`crates/bowerbird-core/src/torrent_hashes.rs`); `a_torrent_goes_over_files_stopped_and_checked` (`crates/bowerbird-indexers/tests/qbittorrent_flow.rs`); `a_torrent_goes_over_files_paused_and_checked`, `partial_is_refused_while_the_incomplete_folder_is_on` (`crates/bowerbird-indexers/tests/transmission_flow.rs`); `a_torrent_goes_over_files_paused_held_back_and_checked` (`crates/bowerbird-indexers/tests/deluge_flow.rs`); `a_torrent_goes_over_files_stopped_and_checked`, `partial_is_refused_while_rtorrent_moves_finished_downloads` (`crates/bowerbird-indexers/tests/rtorrent_flow.rs`)
  - Code: `Engine::cross_seed` (`bowerbird-engine/src/cross_seed.rs`); `partial::pair`, `Engine::make_seed_folder`, `Engine::clear_seed_folders` (`bowerbird-engine/src/partial.rs`); `DownloadClient::add_over_files`
- **5.52** An automation runs at each step you pick, its triggers, and does what you set for the films and shows it holds for. It either has conditions and actions, or is a short script.
  - An automation has one trigger or more. It runs at each of them, so one with two runs twice where a film or show reaches both.
  - `title.requested` runs when something new, or removed earlier, is added, by a person or from a list. An import and a second ask for the same film or show do not run it. Only the name, kind, year, lists and tags are known then.
  - `title.identified` runs when a person or an agent picks which film or show it is. An add that names its entry, as each from search does, is such a pick, and runs it once when it is matched. A match that Bowerbird makes by itself does not run it.
  - `title.metadata_refreshed` runs when a film or show gets its details for the first time, in any way: a want's match, a scan or a list. It runs again each time Bowerbird looks them up.
  - `title.matched` runs when a release is chosen, by Bowerbird or by a person, before the download client gets it.
  - `title.download_started` and `title.download_stalled` run when a download starts and when it has got no data for 10 minutes, also when it never got any. A restart does not run it again for a download still stalled.
  - `title.placed` runs when the files of a release are in the library. Files that a scan finds, or that you match by hand, do not run it.
  - `title.enumerated` runs for each film and show, and `season.enumerated` for each season of a show, one still airing too, once in every run of the schedule `enumerate` (5.54).
  - A list that is found to hold a film or show you already have runs nothing. An automation with a condition on that list sees it the next time it runs.
  - At every trigger an automation can add and remove tags (5.50) and send a webhook (5.53). An automation that tags by what a film or show is should run at `title.identified` and `title.metadata_refreshed`.
  - An automation runs only at its triggers. To save one, turn it on or off, move it or delete it runs nothing and changes no film or show already there.
  - An automation never starts a search, never picks a release and never cancels anything. It cannot make a step wait.
  - Automations on one trigger run from the lowest priority number to the highest, and each sees the tags the one before it left.
  - A tag that an automation adds or removes runs nothing. Each automation runs once and the run ends, also when two of them undo each other.
  - A script reads the film or show, its files, and the release where there is one. It reaches no network, file or setting. Bowerbird sends the webhook, and only to the automation's own URL.
  - Each script gets 2 seconds of its own. One that takes longer is stopped and does nothing, and the next one runs.
  - A script that fails does nothing, and the step goes on. A Warning names the automation, the line and the error. It closes when the automation is saved or deleted, and until then the automation shows Failed.
  - An automation is saved only when its script runs and every test event passes. Beside edited code, the form it came from is kept for Reset and not checked. An agent's save is checked the same way.

  On the pages:
  - Settings > Automations lists the automations in the order they run, with their triggers in words and by name, conditions, actions and last run. One that never ran shows none, and a failed one says Failed. Its own page gives the reason. There you order them, turn each on or off, and add one. The list is in view mode, so a row's switch and its order arrows save at once ([B5](docs/behavior-principles.md#b5-only-what-you-asked)). After many quick presses of the arrows, the order shown is the one saved.
  - With several triggers, the form offers only the conditions that every one of them knows. With `title.requested` those are the kind, year, lists and tags. A condition on any other fact is emptied when that trigger is added, and its row says which fact and why.
  - The form shows no script. Switch to code opens the script the form makes. The first edit turns Switch to form off and Reset on. Reset brings back what the form made and turns Switch to form on again. The page says so above the edited script, and that a save keeps the script. An automation written as a script from the start says that it has no form.
  - An automation can have a description, one line, at the same place in the form and above the script. The list shows it under the conditions, or beside Code. Reset leaves it as it is.
  - Export on an automation's page saves it as a file: its name, description, whether it is on, its triggers, and its form or script. Of a webhook it has the URL and the names of the headers, never a value. Import on the list takes such a file, and opens the add page filled from it. Nothing is stored before Save, and Save waits until each header has a value. Any other file is refused.
  - Under the form or the script, Test runs the automation on made-up events of each of its triggers, and on films and shows you add from your library. Each row names the event, the film or show and what would happen, or the error with its line. A test reads the same tags of a film or show as a real run does, those a person added too, and shows only the tags that would change. At a trigger that has a release, a title of your library is tested with a made-up release of its own name. Nothing is done for real. A change clears the results.
  - Tests: `automations_that_undo_each_other_run_once_each`, `a_failing_automation_holds_up_no_other`, `a_script_that_cancels_is_refused`, `a_save_refuses_what_a_test_event_fails`, `a_description_is_one_line`, `a_form_beside_code_is_not_checked`, `a_made_up_release_has_the_titles_name`, `a_form_at_an_add_tests_only_what_is_known`, `an_automation_takes_several_triggers`, `a_test_event_of_placed_files_has_them` (`crates/bowerbird-automations/src/tests.rs`); `a_failure_stands_with_its_warning_until_a_save`, `an_add_fires_metadata_refreshed_once_with_its_details_and_picked_tags`, `a_test_at_title_requested_says_what_the_add_does`, `a_new_want_fires_title_requested_once`, `a_picked_match_fires_identified_and_a_look_up_metadata_refreshed`, `a_tag_given_at_the_add_places_it`, `every_automation_of_an_event_reads_the_tags`, `an_automation_tags_every_title_a_list_holds` (`crates/bowerbird-wants/src/listed.rs`); `each_step_fires_its_trigger_once`, `a_placed_file_fires_title_placed`, `a_tag_an_automation_changes_starts_no_run_again` (`crates/bowerbird-engine/tests/want_life.rs`); `a_stall_fires_its_automations_once` (`crates/bowerbird-engine/tests/download_faults.rs`); `a_test_and_a_real_run_read_the_same_tags` (`crates/bowerbird-wants/src/want.rs`); `ui/scripts/automations.test.ts`; `an_add_by_its_ids_fires_title_identified_once` (`crates/bowerbird-engine/tests/waking.rs`)
  - Code: `Automation`, `generate`, `Step::run`, `test` (`bowerbird-automations/src/`); `automation::fire`, `automation::refreshed`, `automation::foreseen` (`bowerbird-wants/src/automation.rs`); `Reached::fire`, `automated::download` (`bowerbird-engine/src/automated.rs`); `AutomationList`, `AutomationCheck` (`bowerbird/src/automations.rs`)
- **5.53** An automation can send a webhook to a URL you give it, at any trigger and beside its other actions. It is one `POST` with JSON: the trigger, the automation's name, the film or show, and the season and the release where there is one. The fields are the same at every trigger. [docs/webhooks.md](docs/webhooks.md) is the guide for a receiver.
  - Each webhook is signed with this install's own key, so a receiver can check that it came from here, when it was sent and that it was meant for it. The key is made at the first start. Its public half can be downloaded on the automation's page and in Settings > Advanced.
  - Rotate, in Settings > Advanced, asks first and then makes a new key. The old one signs nothing more, so each receiver needs the new public key.
  - The private key is a secret (9.7). No page, answer, log or export shows it, and no one can set or name it.
  - You can add headers, such as a password the receiver asks for. Each value is a secret (9.7). A new address needs the values typed again. A script can add headers that are no secret. None can replace a header Bowerbird sets itself. The signature is in `X-BB-Sig`, which stands first among the headers and cannot be edited or removed.
  - A webhook is sent within about a second, after its step is stored. It holds up no step, and no answer changes one. A step that is not stored sends none.
  - Each is sent by a Task of its own (8.43), which the pages show under the name the automation had when it was queued, also once that is deleted. It waits behind no other Task and holds back none, and one that waited while Bowerbird stopped goes out after the next start. An answer other than 2xx, a redirect, or none in 10 seconds is a failure. The automation then shows Failed, and a Warning says why.
  - A failed webhook is sent again after 5 minutes, then after 10, and so on up to an hour apart, until it is taken. Once a webhook of an automation is taken, those of it that wait are sent at once, oldest first. Its Warning closes when a later webhook of that automation is taken, or when the automation is saved or deleted. Deleting the automation, turning it off or removing its URL drops those that wait: their tasks end as canceled, and none is sent. The line in Activity then says what was done and how many were not sent, and the question before a delete says that waiting webhooks are not sent.
  - In a form the URL and headers stand beside the action and go when it is removed. In code they are always shown.
  - The address can be on your own network or on the internet, with http or https. A link-local address is refused, also when a name leads there. The refusal says why.
  - Test shows what would be sent, and sends nothing.
  - Tests: `a_form_sends_a_webhook_of_one_shape_at_every_trigger`, `a_save_refuses_a_webhook_that_could_not_be_sent`, `a_signature_holds_for_its_body_header_and_key_alone` (`crates/bowerbird-automations/src/tests.rs`); `a_webhook_waits_with_its_step_until_it_is_sent`, `a_webhook_sent_closes_no_script_warning` (`crates/bowerbird-wants/src/listed.rs`); `a_webhook_arrives_signed_and_with_its_headers`, `a_webhook_not_taken_is_sent_again_until_it_is`, `a_webhook_taken_makes_the_waiting_ones_due`, `a_webhook_is_a_task_the_pages_show`, `a_save_that_drops_waiting_webhooks_ends_their_tasks`, `the_key_and_the_header_values_never_leave`, `a_moved_webhook_needs_its_header_values_again`, `a_key_is_made_once` (`crates/bowerbird/src/webhooks.rs`); `a_webhook_goes_home_or_out_and_to_no_link_local_address` (`crates/bowerbird-core/src/url_field.rs`); `a_name_that_leads_to_a_refused_address_is_refused` (`crates/bowerbird-http/src/webhook_client.rs`); `ui/scripts/automations.test.ts`
  - Code: `Webhook`, `WebhookRequest`, `WebhookKey` (`bowerbird-automations/src/`); `keep_webhook`, `queue_webhooks`, `webhook_tried` (`bowerbird-wants/src/automation.rs`); `WebhookSend`, `Engine::send_webhooks_at` (`bowerbird-engine/src/webhook_task.rs`); `Webhooks`, `WebhookKeyGet`, `WebhookKeyRotate` (`bowerbird/src/webhooks.rs`); `WebhookClient` (`bowerbird-http/src/webhook_client.rs`); `WebhookFields` (`ui/src/pages/AutomationWebhook.tsx`), `WebhookKey` (`ui/src/webhook-key.tsx`)
- **5.54** An automation can mark what you hold for cleanup. Bowerbird ships no such automation, and marks nothing by a rule of its own.
  - The schedule `enumerate` runs every 4 hours (3.7). It goes through every film and show and each season, and runs the automations of `title.enumerated` and `season.enumerated` on each. Last run says how many films and shows were marked.
  - Mark for cleanup marks the film, show or season the automation runs on. An automation with it, or a script with `cleanup_mark()`, is saved only when it has no other trigger than these two. The form keeps the action when another trigger is added, says at its row which two it needs, and is not saved until the trigger or the action is removed. In the menu of the actions it is off with the same words.
  - What has no file is not marked. What is marked already keeps its first date. A mark stays when the conditions no longer hold, and when a better file takes the place of the one it has.
  - A show and one of its seasons can both be marked. An approval of the show is one of its seasons' marks too, and Activity > Cleanup lists the show as one row, unless a season differs from it (5.55). A show's mark leaves out its kept seasons.
  - A mark takes Wanted off, so nothing more is searched for: no missing episode, no better file and no new episode of that season. On a whole show it takes off every season and New episodes. A running download of it is canceled. While one is being moved into the Library, the mark waits for the next run of `enumerate`.
  - While the mark stands, the tick of the season and the New episodes of a marked show cannot be turned on, and Search and Choose are off, on a marked film too. Each says to keep it first, and the API refuses the same. Only Keep asks for it again: an import, a scan or an answer to a warning leaves the mark and what it stopped as they are.
  - Keep ends the mark, and no automation marks it again. It wants the film or the season again, whatever was wanted before the mark, and searches for what is missing. On a show it wants the seasons that have files, and New episodes stays off until you turn it on. With no Profile, nothing is wanted until you pick one.
  - Only what is marked can be kept, and Keep stays for good, also once its files are deleted. The page says so while there is a file.
  - A mark and its approval end with the last file, however it went, and Keep stays. They also end when the film or show is matched to another entry or joined with another one, and for both seasons when an episode you hold moves from one to the other. Wanted then stays off. When a film or show is removed, its Keep goes too.
  - Marking, approving and keeping delete nothing. What is approved is deleted when room is needed (5.56).
  - `title_update` keeps: `keep` for a film or show, and `seasons_kept` for seasons. `title_read` gives the marks and Keeps as `cleanup`.
  - Tests: `a_mark_needs_a_file_and_the_first_one_stays`, `a_season_is_marked_by_its_own_files_and_beside_its_show`, `a_mark_wants_nothing_of_what_it_is_on`, `a_marked_show_wants_nothing_and_keep_wants_the_seasons_with_files`, `keep_wants_a_season_whatever_it_was_before`, `a_kept_season_stays_wanted_under_its_shows_mark`, `only_what_is_marked_is_kept`, `nothing_more_is_wanted_of_what_is_marked`, `keep_with_no_profile_wants_nothing_yet`, `a_mark_ends_with_its_last_file_and_keep_stays`, `a_better_copy_keeps_the_mark`, `an_episode_moved_to_another_season_ends_both_marks`, `two_titles_joined_keep_what_either_kept_and_no_mark`, `a_removed_title_is_kept_no_more`, `another_match_ends_the_mark_and_not_keep` (`crates/bowerbird-wants/src/cleanup.rs`); `each_trigger_marks_its_own`, `a_form_on_both_triggers_reads_the_season_or_the_title`, `tags_of_a_pass_are_written_once`, `a_failed_automation_marks_nothing_and_warns_once`, `a_title_removed_during_the_pass_is_passed_over`, `a_test_marks_what_the_pass_would` (`crates/bowerbird-wants/src/enumerate.rs`); `cleanup_mark_is_refused_at_other_triggers` (`crates/bowerbird-automations/src/tests.rs`); `a_marked_season_is_wanted_only_once_kept`, `keep_searches_for_what_is_missing`, `nothing_but_keep_wants_what_is_marked`, `a_season_with_a_download_moving_in_is_marked_later`, `a_new_profile_wants_nothing_of_what_is_marked`, `deleted_seasons_end_their_marks_and_keep_stays`, `files_a_scan_finds_gone_end_their_marks`, `another_match_ends_the_marks` (`crates/bowerbird-engine/tests/cleanup.rs`); `a_marked_film_gets_no_upgrade_until_kept` (`crates/bowerbird-engine/tests/better_copies.rs`); `ui/scripts/automations.test.ts`, `ui/scripts/want-actions.test.ts`
  - Code: `cleanup::mark`, `cleanup::keep`, `cleanup::refuse_marked`, `cleanup::settle` (`bowerbird-wants/src/cleanup.rs`); `enumerate` (`bowerbird-wants/src/enumerate.rs`); `Engine::enumerate` (`bowerbird-engine/src/cleanup.rs`)
- **5.55** What is marked for cleanup waits for an approval, by a person or by itself.
  - Activity > Cleanup lists it under Pending, the one added first on top, with its size, when its newest file came, when it was marked and where its deletion stands: "Deleted after 5 days if room is needed", "Deleted if approved and room is needed" while the timer is off, or "Deleted when room is needed" once approved. A show marked whole is one row, and a season has none while its state and date are the show's. A season has its own row, with its own date and buttons, when it is kept while its show is marked, is approved while its show waits, or is approved sooner by itself because its own mark is older. The show's size leaves out the seasons with their own row, and with no other files the show has no row. The number on the tab, and beside Activity in the menu, counts the films and shows with something not approved yet. With Cleaned up below it, Pending scrolls in its own box.
  - Approving a whole show, by a person or by itself, approves the marks of its seasons too, one set later as well. The tab, the page and the number say the same. A season approved on its own, or marked under a show that is not marked, stays its own.
  - Approve asks first, names the film, show or season and its size, and says that its files are deleted when room is needed, now or later. For a whole show it also names each season with its own row that the approval covers, and the size is of all of them. A kept season is not in that size, and is named as kept. Once approved, the row has only Keep.
  - Keep takes the row off the list (5.54). A season kept under a marked show stays on it as "Kept from cleanup", with no button. Keep on the show keeps every season, also those with their own date and Keep.
  - The page of a film or show says the same words, and a season that differs from its show as on the tab says its own. A marked season's row is amber, with Keep in it and its Wanted tick off. A marked film or whole show has an amber Cleanup row under the settings, with the Keep of all of it: only a season that differs from its show has a Keep of its own too. That row says No upgrades, unless a kept season is still wanted. The `?` beside Cleanup, and the tooltip of Keep, say that Keep is for good. The tooltip of a whole show's Keep says instead, here and on the tab, that it keeps every season, also those with their own date and Keep. Once kept, the row says so in gray and has no button. While something waits or is approved, a Cleanup link beside Activity opens the tab. With nothing marked or kept, the page shows none of it.
  - While `cleanup.auto_approve.enabled` is on, as at first, a mark is approved by itself once it is `cleanup.auto_approve.after` old, 14 days at first. What is approved stays approved when the settings change. Both stand in Settings > Automations, under Auto-approve.
  - In Shadow, marks and approvals work the same.
  - Each mark, approval and Keep is an Event in Activity. A mark names its automation, and an approval the person, or Bowerbird.
  - `cleanup_list` and `cleanup_approve` give agents the same.
  - Tests: `a_mark_is_listed_approved_and_kept`, `a_shows_approval_is_of_its_seasons_too`, `a_season_that_differs_from_its_show_has_its_own_row`, `a_season_due_before_its_show_has_its_own_row`, `a_show_says_all_that_its_approval_covers`, `a_show_with_each_season_approved_is_its_seasons`, `the_timer_approves_by_its_settings` (`crates/bowerbird-engine/tests/cleanup.rs`); `only_what_is_marked_and_not_kept_is_approved`, `the_timer_approves_at_its_day_and_never_what_is_kept`, `the_timer_approves_a_show_once_with_its_seasons`, `a_row_counts_what_its_approval_covers`, `a_row_says_when_the_timer_approves_it` (`crates/bowerbird-wants/src/cleanup.rs`); `ui/scripts/words.test.ts`, `ui/scripts/cleanup-state.test.ts`
  - Code: `cleanup::pending`, `cleanup::approve`, `cleanup::approve_older` (`bowerbird-wants/src/cleanup.rs`); `CleanupList`, `CleanupApprove`, `Engine::approve_marks` (`bowerbird-engine/src/cleanup.rs`); `Cleanup` (`ui/src/pages/Cleanup.tsx`); `CleanupLine` (`ui/src/title-lines.tsx`); `seasonMark` (`ui/src/cleanup-state.ts`)
- **5.56** Bowerbird deletes what is approved for cleanup when room is needed, and only then.
  - Room is needed on a media path with less free than `cleanup.free_space_below`, 100 GB at first. It is also needed where a release does not fit, on the disk it is downloaded to or placed on, and where a downloaded file has no room to be placed. Media paths on one disk need room together. A disk whose free space cannot be read needs none.
  - It goes one film or season at a time, the one added first, by its newest file. An approved show goes season by season, and its episodes without a season go together. Before each one the free space is read again, and it stops when there is enough.
  - No more than `cleanup.delete_at_most` goes, 500 GB in a day at first, or in a week. It is one limit for all disks, and counts what was deleted in the last 24 hours or 7 days. A film or season larger than what is left of it stays whole, and the next one that fits goes. Its row then names the limit and how much of it is used.
  - Some deletes free nothing, as while the download still seeds from the same file. Bowerbird does not wait for the space: it goes on with the next, up to the limit. The download and its files are not touched.
  - What is kept (5.54) or not approved is never deleted. Right before the delete everything is checked again, so a Keep a moment before still holds.
  - What is deleted is no longer wanted. A show approved whole also loses New episodes.
  - An approved film or season stays whole, and its row in Activity > Cleanup says why, without a reload, while its media path is not loaded, its folder is read-only, a download of that film or season is moving into the library, or one of its files is not the size the last scan read. It also stays when none of its files can go: each is missing, a link, another film's or show's too, or holds an episode of another season. Where only some can go, those go and the rest stay.
  - A delete that fails for one file goes on with the others. Activity says that files are left, and the task names them. After a restart in the middle, nothing more of that film or season is deleted. Activity says that files are left, the limit counts only what went, and the next scan takes in what is still there.
  - When Cleanup deletes the last files of a film or show that wants nothing more, with no season wanted and New episodes off, Bowerbird removes it too. An ended show wants no new episodes, whatever its New episodes was. Activity says so, and no list or scan brings it back, as when you remove it. Bowerbird never does this when you delete the files yourself or take Wanted off.
  - Activity > Cleanup lists what was deleted under Cleaned up, the newest on top, with its size, when and why: Low space, No room for a download, or No room to place a file, and whether files are left. Each delete is an Event in Activity. One where every file stayed is only an Event, which says that nothing was deleted.
  - In Shadow nothing is deleted or removed. While room is needed for what is approved, its row in Activity > Cleanup says that Bowerbird moves and deletes no files in Shadow.
  - Both settings stand in Settings > Automations, under Cleanup.
  - Tests: `only_what_room_is_needed_for_goes_and_the_first_added_first`, `nothing_goes_that_is_not_approved_or_is_kept`, `a_kept_season_stays_when_its_whole_show_is_approved`, `the_timer_approves_and_a_kept_show_keeps_every_season`, `a_download_of_another_season_holds_nothing_back`, `never_more_than_the_limit_goes`, `a_limit_of_0_deletes_nothing`, `a_delete_that_frees_nothing_does_not_stop_the_next`, `an_unread_disk_needs_no_room`, `a_changed_reason_is_told_to_open_pages`, `what_cannot_go_stays_whole_and_the_next_goes`, `a_file_another_season_needs_stays`, `a_file_of_two_titles_stays`, `the_task_judges_again`, `two_looks_at_once_queue_one_delete`, `what_is_deleted_is_no_longer_wanted`, `a_title_left_empty_and_unwanted_is_removed`, `a_person_who_deletes_the_last_files_keeps_the_title`, `a_download_or_a_file_with_no_room_deletes_too`, `in_shadow_nothing_is_deleted`, `a_delete_that_fails_part_way_says_what_went`, `a_delete_cut_short_is_ended_and_not_made_again`, `random_shelves_lose_what_the_rule_says_and_no_more` (`crates/bowerbird-engine/tests/cleaning_up.rs`); `the_folders_short_of_room_are_named` (`crates/bowerbird-engine/src/engine.rs`); `ui/scripts/units.test.ts`, `ui/scripts/words.test.ts`
  - Code: `Engine::clean_up`, `Engine::clean_up_unit` (`bowerbird-engine/src/cleaning_up.rs`); `cleanup::approved`, `cleanup::next`, `cleanup::unselect` (`bowerbird-wants/src/cleanup.rs`); `cleaned_up` (`bowerbird-wants/src/cleaned_up.rs`); `CleanupSettings` (`bowerbird-engine/src/cleanup_settings.rs`); `Cleanup` (`ui/src/pages/Cleanup.tsx`)

## 6. When things come out

- **6.1** A film or episode reads Not out yet until it counts as out. Once it is out, Bowerbird searches for it.
  - A film is out from its earliest date: cinema, digital or disc, whichever comes first. With no cinema date, the source's premiere date counts as one.
  - A film with no date at all is out once its year has ended. With no date and no year, it stays Not out yet.
  - An episode is out the day after it airs. For example, an episode that airs today is out tomorrow.
  - An episode with no air date is out once a later episode of its season is out, because it must have aired before that one. With no later episode out, it stays Not out yet. This does not apply to specials, because they are not numbered in airing order.
  - A film or episode, specials included, that Bowerbird holds, is downloading or is already looking for counts as out, whatever its dates say.
  - A release seen on a tracker does not make a film out.
  - The add dialog, Choose and the page of a film or show always agree on what is out.
  - A film that is out with nothing acceptable found then waits for a feed, or for a search you ask for (3.2).
  - Tests: `a_film_is_out_at_its_earliest_date`, `a_film_with_no_dates_is_out_once_its_year_ends` (`crates/bowerbird-upstream/src/metadata_types/metadata.rs`); `a_film_with_no_dates_and_this_years_year_reads_not_out_yet`, `a_film_with_no_dates_and_no_year_reads_not_out_yet` (`crates/bowerbird-wants/src/want.rs`); `a_film_whose_only_date_is_a_cinema_date_of_yesterday_is_out`, `a_film_whose_cinema_date_is_tomorrow_is_not_out`, `a_digital_date_earlier_than_the_cinema_date_decides` (`crates/bowerbird-core/src/part.rs`); `a_film_is_searched_once_its_premiere_or_its_year_is_past`, `a_film_out_since_yesterday_with_nothing_acceptable_is_searched_once` (`crates/bowerbird-engine/tests/want_life.rs`); `an_episode_is_out_the_day_after_it_airs`; `a_stored_part_is_out_whatever_its_dates_unless_unreleased_or_skipped`; `otherwise_its_dates_decide`; `a_special_follows_the_same_rule`; `an_undated_episode_is_out_with_the_first_later_one_of_its_season`; `an_undated_episode_goes_missing_once_a_later_one_is_out`; `an_undated_episode_before_an_aired_one_is_added_missing`; `a_pack_waits_for_every_episode_to_be_out_and_is_never_taken_over_one_left_out` (`crates/bowerbird-engine/tests/season_packs.rs`); `a_part_is_out_by_its_dates_or_its_state_on_every_page` (`crates/bowerbird-engine/tests/out_rule.rs`)
  - Code: `ReleaseDates::out_day`, `ReleaseDates::film_year`; `part::is_out` (`bowerbird-core/src/part.rs`); `Movie::into_metadata`, its primary-date fallback (`bowerbird-upstream/src/tmdb.rs`); `part::out_day` (`bowerbird-core/src/part.rs`); `want::add_part`, `want::mark_out` (`bowerbird-wants/src/want.rs`)
- **6.3** Bowerbird looks each matched film and show up again at its metadata source, to learn new episodes and changed facts. An hourly run looks up each one whose stored facts are too old:

  | The film or show | Looked up again once its facts are over |
  |---|---|
  | a show that still airs: its source does not say it has ended | 1 day old |
  | a film not released yet, or with no date | 1 day old |
  | a film released under a month ago | 7 days old |
  | a film released at least a month ago, or a show that has ended | 30 days old |
  | a film released, or a show that ended, at least 5 years ago | 180 days old |

  - A film counts from its earliest release date (6.1). A show counts from the last date an episode aired, never from its first year. A month is 30 days.
  - It makes no difference whether a request is open, done, canceled or missing.
  - A feed release for an episode the show does not list yet has the show looked up at once (3.12).
  - Matching a film or show counts as a look-up. The facts are new again at each look-up that succeeds, also when a saved answer or the relay's cache gave the answer. The time is stored, so a restart makes nothing due.
  - A film whose date is learned or moved this way is searched for once it is out.
  - An episode the source stops listing is no longer searched for.
  - An answer that lists no episodes changes nothing when the last answer listed some. A show whose source never listed its episodes takes that answer like any other.
  - Asked to look up one film or show, Bowerbird asks the source itself once, not its saved answer.
  - Asked to look up every show, Bowerbird reads the saved answers. It queues one Task for each show whose request may still grow, and answers at once (8.43). Each Task ends Done or Failed, and a failed one keeps why. Asking again while they wait queues none twice.
  - Tests: `refreshing_every_show_queues_a_task_per_show_and_each_says_how_it_went`; `a_closed_want_waiting_on_an_unreleased_episode_is_still_refreshed`; `a_show_is_done_once_it_ends_and_reopens_when_it_returns`; `a_dropped_part_lets_its_want_be_done_and_a_relisted_one_reopens_it`; `an_answer_with_no_episodes_changes_nothing`; `a_show_whose_source_never_listed_its_episodes_is_refreshed` (`crates/bowerbird-engine/tests/metadata_refresh.rs`); `facts_age_by_release_date` (`crates/bowerbird-engine/src/pacing.rs`); `a_film_not_out_yet_is_looked_up_daily_until_it_is_out` (`crates/bowerbird-engine/tests/want_life.rs`); `refreshing_one_title_asks_past_the_cache_once_and_every_show_does_not` (`crates/bowerbird-engine/tests/refresh.rs`); `a_show_that_still_airs_is_looked_up_daily_from_its_match_and_an_ended_one_is_not` (`crates/bowerbird-engine/tests/refresh.rs`); `an_ended_show_is_done_once_its_missing_episode_is_dropped_not_at_an_empty_answer`, `a_show_is_looked_up_as_often_as_it_may_change`, `a_cancel_stops_the_download_and_keeps_the_held_files` (`crates/bowerbird-engine/tests/flow.rs`)
  - Code: `pacing::refresh_age`; `Engine::refresh_titles_since` (`bowerbird-engine/src/engine.rs`); `want::filled_titles`; `want::refreshed_shows`; `refresh` (`bowerbird-metadata/src/operations.rs`), `past_the_cache` (`bowerbird-core/src/plugin/metadata_source.rs`)
- **6.5** Switching to another metadata source keeps each film and show and its files. An episode on disk that the new source does not list stays too.
  - For a show read from TheTVDB, a file on disk can carry a number that TheTVDB's aired order does not have, but another numbering does. The file then belongs to the episode of that other number, with no Warning. Every other numbering that has the number must mean the same episode, and that episode must hold no file yet.
    - A special can carry TMDB's number. Bowerbird asks TMDB for the show's list only when a held special needs it. TMDB's special and TheTVDB's are the same when they have the same name, no other episode in either list has that name, and they aired within 30 days of each other. A file name that gives another episode name rules it out.
    - TheTVDB's other orders, like the DVD order, count only when the file name also gives the episode's name, and no other episode of the show has that name.
    - A file whose number the aired order has is always that episode.
  - When no other numbering settles such a file, one Warning per show names those files. It reads Not in the episode list. The files stay, whatever you answer.
  - Never warn again closes the Warning, and Bowerbird never asks about those episodes again. Dismiss only sets it aside (7.6): it returns when the show gets another such episode.
  - An episode the source lists later leaves the Warning at the next look-up. When none is left, the Warning closes by itself.
  - Tests: `switching_a_show_between_sources_keeps_its_title_and_says_what_it_cannot_keep` (`crates/bowerbird-metadata/tests/tvdb_switch.rs`); `unlisted_parts_say_whether_the_source_ever_listed_them`, `a_special_under_tmdbs_number_joins_its_listed_episode_unless_that_holds_a_file` (`crates/bowerbird-wants/src/want.rs`); `a_file_with_an_unlisted_number_is_the_one_episode_every_other_list_says`, `a_special_another_order_numbers_otherwise_is_none` (`crates/bowerbird-wants/src/other_order.rs`); `a_special_thetvdb_has_no_number_for_is_found_in_tmdbs_list` (`crates/bowerbird/src/relay_answers.rs`); `switching_a_film_between_sources_keeps_its_title_and_file` (`crates/bowerbird-metadata/tests/switch.rs`)
- **6.7** For a show read from TheTVDB, Bowerbird keeps each episode's TheTVDB id. It also keeps the show's other episode orders, like the DVD order, joined to the episodes by those ids (4.13). Agents can read both on the show.
  - When TheTVDB lacks one page of a show's episodes, the pages before it are kept.
  - A show stored without them, such as one read from TMDB, gets them at its next look-up from TheTVDB. Its episodes, files and request stay as they were.
  - A show stored from Skyhook, a source that is gone, still reads as it was stored.
  - A wrong TheTVDB key raises a Warning that names TheTVDB. Choosing another source for shows closes that Warning.
  - Neither the key nor its sign-in reaches a log or a page.
  - Tests: `shows_come_from_thetvdb_with_the_key_and_their_orders_join_by_episode_id`; `a_show_lists_every_aired_episode_with_its_tvdb_id`; `a_show_keeps_the_orders_it_has_by_episode_id`; `a_show_stored_without_episode_ids_gains_them_and_orders_and_keeps_its_files`; `a_wrong_key_raises_a_warning_naming_thetvdb`; `a_refused_token_signs_in_again`; `a_missing_page_of_episodes_keeps_the_pages_before_it`; `a_title_and_a_part_stored_before_episode_ids_read`; `a_show_stored_from_skyhook_reads` (`crates/bowerbird-wants/src/want.rs`); `a_warning_closes_once_no_call_goes_to_its_source`
- **6.8** A request for a show whose source lists no episode yet reads Not out yet, on its page and on Wants. It never reads done, even if the show has ended.
  - When the source lists its first episodes, a request for the whole show takes them, even with New episodes off.
  - Tests: `a_show_listing_no_episode_reads_unreleased`; `new_episodes_only_on_a_running_show_is_never_done`; `ui/scripts/words.test.ts`; `a_whole_show_matched_before_any_episode_takes_the_first_ones_listed` (`crates/bowerbird-engine/tests/refresh.rs`); `a_title_listing_nothing_takes_its_first_parts_as_before_or_later`; `a_name_is_not_listed_when_the_scope_would_take_what_the_title_lacks`; `a_feed_release_not_listed_yet_looks_the_show_up_hourly_until_it_is_and_is_chosen` (`crates/bowerbird-engine/tests/unlisted_episodes.rs`)
  - Code: `WantFacts::lists_none`, `WantState::of` (`bowerbird-core/src/want.rs`); `titleState` (`ui/src/words.ts`); `Announced::given`, `Scope::includes` (`bowerbird-core/src/want.rs`)
- **6.14** By default, films and shows come through a relay, which needs no key of yours. Through it, films come from TMDB and shows from TheTVDB. Bowerbird asks one relay address, and never another relay in its place. The project's relay is the default, Reset puts it back, and you may set your own relay's address instead. A source you saved stays. A saved choice of Radarr's metadata service or Sonarr's Skyhook, which are gone, is read as the relay.
  - When the relay refuses or does not answer, Bowerbird asks TMDB or TheTVDB itself, if you set that source's key.
  - Without that key, your films and shows keep what they have. You get one Warning, which names the relay and why it refused.
  - A relay that does not serve TMDB or TheTVDB counts as refusing. Its refusal never makes a film or show read as not found.
  - No key of yours and no sign-in goes to a relay.
  - With the address empty, the relay cannot be used. Set your own keys and pick TMDB or TheTVDB instead.
  - Settings > Metadata ends with a credit and the logo of each source in use. The last step of setup shows the logos of TMDB and TheTVDB. The page of a film or show has one line, which names both and links to them. No other page or dialog shows a credit. A relayed source gets the credit the relay gives for it.
  - Settings > Metadata has one Relay switch, on by default. It is on when films or shows use the relay.
  - Turned on, both use the relay, and the page shows its address and not the key boxes.
  - Turned off, films use TMDB and shows use TheTVDB. The page then shows a box for each key, saved as Secrets, and not the relay's address.
  - The TMDB box reads required while no TMDB key is set. The TheTVDB box reads required while shows use TheTVDB with no key.
  - Every `tmdb` and `tvdb` setting is on that page, TMDB's rate limit and TheTVDB's PIN included.
  - The page can delete the metadata caches, after it asks. They hold what the sources and the relay answered, for up to a day. Every film and show that is not removed is then due, whatever its age, so the next run of the metadata refresh looks each up again (6.15). The question says so. A delete that fails shows its error in the question, which stays open.
  - Tests: `a_film_and_a_show_through_the_relay_read_as_direct_and_no_key_reaches_it`, `a_refusing_relay_waits_its_retry_after_then_the_own_key`, `each_refusal_of_the_relays_own_goes_on_to_the_own_key`, `a_relay_that_does_not_serve_tmdb_is_unavailable_never_not_found`; `a_fresh_instance_uses_the_project_relay_address`, `reset_sets_the_relay_address_back_to_the_project_one`, `an_own_relay_address_is_asked_like_the_project_one`, `a_refused_relay_falls_back_to_the_own_key_not_to_another_address`, `an_empty_relay_address_asks_no_relay` (`crates/bowerbird/src/relay_source.rs`); `the_project_relay_address_is_spelled_once` (`crates/bowerbird/tests/source_rules.rs`)
  - Code: `Relay` (`bowerbird-metadata/src/relay.rs`), `PROJECT_RELAY`, `CacheClear` (`bowerbird-http/src/cache/operations.rs`), `MetadataCaches` (`ui/src/pages/Settings.tsx`), `MetadataSettings` (`bowerbird-metadata/src/metadata_settings.rs`), `MetadataClient::relayed` (`bowerbird-http/src/metadata_client.rs`); `MetadataCredits`, `RelayNotices` (`ui/src/attribution.tsx`)
- **6.15** The `metadata_refresh` schedule looks films and shows up again at a steady pace, however many are due (6.3).
  - Each run queues one `title.refresh` Task for each film and show that is due. These are background Tasks, so no page shows them (8.43). One that waits already is not queued twice, and a restart drops none.
  - Look-ups go one at a time, and at most one starts each second. A slow source makes the run slower, and its own limit always holds. The first look-ups of films and shows a scan or an import brought keep the same pace and go first (8.6).
  - A look-up takes a saved answer when there is one. Through the relay it is one call. With your own keys, a film is one call to TMDB, and a show is one call to TheTVDB and one for each page of each of its episode orders.
  - What is due most often goes first, and then what has waited longest.
  - A film or show stored without the facts that conditions read (5.50) is due at once, whatever its age. An older Bowerbird stored them so. A removed one is left out.
  - A failed look-up keeps what is stored, and its Task keeps why. Only when the source answers that it does not know the film or show does the Task wait a day, then two, up to a week. After any other failure it runs again in 5 minutes: no answer, an error or a refusal, a show answered with no episodes, or an error of Bowerbird's own database. Each such failure in a row adds 5 minutes, up to an hour, and the first good answer ends the wait. The two waits count apart. One the source never answered for is no failed look-up: Bowerbird was leaving the source alone, its daily quota was spent, it asked Bowerbird to wait, or a page in front of the relay came back (6.18). This holds for the relay and for your own key. It is tried again when that wait ends, or after an hour when no end is known. No Warning shows for old facts. One that an older Bowerbird left open closes at the next start.
  - Deleting the metadata caches (6.14) makes every film and show due once, but a removed one. A wait after a failed look-up ends with it. Nothing is looked up until the next run.
  - Run now on `metadata_refresh` only starts the hourly run early. It queues the films and shows that are due, and no others. One that waits after a failed look-up keeps its wait.
  - A removed film is looked up once its facts are over 180 days old, whatever its release date. It leaves no line in Activity, and it stays removed. A removed show is not looked up. Its text is dropped instead (6.16).
  - Posters are not stored. The browser loads them from the source.
  - Tests: `a_title_is_looked_up_again_by_age_and_takes_what_the_source_says`, `an_old_library_is_looked_up_one_a_second_newest_first`, `a_failing_refresh_keeps_the_stored_data_and_backs_off`, `a_source_that_is_down_is_asked_again_within_the_hour`, `an_outage_and_an_unknown_title_wait_by_their_own_counts`, `a_database_error_holds_a_title_for_minutes`, `a_show_answered_with_no_episodes_is_asked_again_in_minutes`, `a_lookup_held_back_starts_no_backoff_and_is_tried_when_its_wait_ends`, `a_removed_film_is_looked_up_at_180_days_and_says_nothing`, `runs_queue_each_due_title_once_across_a_restart`, `deleting_the_caches_makes_every_title_due_once`, `a_title_with_no_stored_facts_is_looked_up_once_at_the_next_run` (`crates/bowerbird-engine/tests/metadata_refresh.rs`), `run_now_on_metadata_refresh_queues_only_the_titles_that_are_due` (`crates/bowerbird/src/schedule_work.rs`), `what_an_older_build_warned_of_and_nothing_raises_now_is_closed` (`crates/bowerbird-wants/src/warning.rs`)
  - Code: `Engine::refresh_titles_since`, `Engine::work_background_at` (`bowerbird-engine/src/engine.rs`); `pacing::NOT_KNOWN_BACKOFF`, `pacing::fault_wait` (`bowerbird-engine/src/pacing.rs`); `want::filled_titles`; `warning::close_no_longer_raised`
- **6.16** Bowerbird drops the text a source describes a film or show with once it is too old. That text is its poster link, other names, genre, rating, show type, status and the other facts that conditions read (5.50).
  - A film or show loses the text 181 days after the last good answer, because TMDB's terms let its data be kept six months. A removed film does too. The next look-up that succeeds brings the text back.
  - A removed show loses the text at five months.
  - The name, year, ids, tags, release dates and episodes stay. A show that is not removed also keeps its status and its other episode orders, because they decide which episodes a release holds.
  - Without the text, a film or show matches releases by its name alone. A removed show asked for again is looked up at the next run (6.15).
  - An Activity entry keeps the name, year and ids of its film or show for as long as the entry itself is kept, removed or not and however old they are. It never holds that text. An older Activity entry that still holds the text loses it at five months and keeps its place.
  - The daily `pruning` run drops the text, whatever `pruning.keep_activity` says.
  - Tests: `an_event_keeps_a_titles_name_and_year_and_not_how_its_source_describes_it` (`crates/bowerbird-core/src/store/event_log.rs`); `an_event_older_than_five_months_loses_its_titles_source_text_and_keeps_its_place`, `a_title_not_refreshed_loses_its_source_text_and_keeps_what_names_it`, `a_title_asked_for_again_after_its_text_went_is_due_for_a_refresh` (`crates/bowerbird-wants/src/retention.rs`)
  - Code: `DESCRIBED` (`bowerbird-core/src/title.rs`); `event_log::append`, `event_log::forget_described_before`; `want::forget_described`; `Retention::forget_described`
- **6.17** A look-up that changes what a film or show shows leaves one line in Activity, unless the film is removed. The line names a new name, the tags added and removed, and a new poster. A look-up that changes none of these leaves no line.
  - A look-up runs the automations on `title.metadata_refreshed` (5.52), and only they change tags then. A tag a person added or removed stays as it is.
  - Tests: `a_refresh_logs_the_tags_and_poster_it_changed_but_keeps_a_persons_tags`, `a_refresh_that_changes_nothing_logs_nothing`, `a_refresh_takes_the_new_name_and_keeps_the_old_as_an_alias` (`crates/bowerbird-wants/src/want.rs`)
  - Code: `want::refresh_change`, `automation::refreshed` (`bowerbird-wants`)
- **6.18** Bowerbird follows the pace and the paths each relay gives, and leaves a relay alone when the relay asks for that. While it does, your own key answers if you set it (6.14).
  - Pace: Bowerbird reads the pace and paths at the first call after a start, and again when the relay says they expire. The last ones read hold through a restart while the relay is down.
  - A relay that gives no pace is asked at most 120 times a minute, 20 at once. A relay that lists no paths is asked for any path. Otherwise Bowerbird never asks for a path the relay does not serve.
  - Too old: a relay may say this Bowerbird is too old. It is then not asked until you update Bowerbird or the relay changes the version it asks for. If the relay only refused a call, it is asked again after a day. You get one Warning, which says to update Bowerbird or set your own keys.
  - Busy: a relay may answer 503 and say when to ask again. Bowerbird waits that long, but never more than 5 minutes. A relay busy with searches still gets look-ups, and the other way around.
  - Not the relay: a 403 or 5xx page that is not the relay's own comes from something in front of it. So does one with no body. That address is not asked for 5 minutes. Each further such page in a row adds 5 minutes, up to 60. An answer from the relay itself, or a restart, starts again at 5. Without your own key, the one metadata Warning says so. The page itself is never shown.
  - Silent: an answer that stops part way is asked for again on a new connection. For a day after that, each answer from that relay comes on a new connection.
  - Bowerbird sends the same query to a relay in one fixed order.
  - Tests: `a_served_pace_is_the_addresss_rate_limit`, `a_served_per_day_once_spent_sends_the_days_calls_to_the_own_key`, `the_document_is_fetched_again_after_keep_secs_and_its_new_pace_holds`, `a_document_kept_from_before_a_restart_holds_while_the_relay_is_down`, `with_no_document_the_built_in_defaults_hold`, `a_path_the_document_does_not_serve_is_never_called`, `a_relay_that_says_bowerbird_is_too_old_is_not_asked_again_and_one_warning_says_so`, `a_min_version_above_bowerbird_warns_with_no_call_and_a_lower_one_asks_again`, `a_503_with_retry_after_pauses_lookups_and_says_when_to_ask_again`, `an_answer_from_the_file_cache_leaves_too_old_open`, `a_refused_own_key_raises_its_own_warning_beside_too_old`, `an_edge_page_holds_the_address_and_the_own_key_answers`, `a_restart_ends_the_stop_after_an_edge_page`, `a_relay_held_back_beside_a_refused_own_key_is_asked_again_when_its_stop_ends`, `a_relay_that_failed_beside_an_own_key_held_back_is_a_failed_lookup`, `an_edge_page_with_no_own_key_is_the_one_metadata_warning_and_is_never_shown`, `a_search_503_pauses_searches_alone_and_at_most_five_minutes` (`crates/bowerbird/src/relay_source.rs`); `a_silent_relay_answer_is_asked_again_and_each_answer_after_gets_a_new_connection`, `a_relay_query_goes_out_in_one_order_whatever_the_callers`, `an_answer_of_the_relays_own_makes_the_next_edge_page_a_first_one`, `a_call_is_held_back_unless_the_source_answered_for_the_title`, `a_spent_quota_holds_a_call_back_until_it_resets` (`crates/bowerbird-http/src/metadata_client.rs`); `a_served_path_takes_only_its_query_names`, `each_edge_page_in_a_row_adds_five_minutes_up_to_an_hour`, `a_min_version_above_this_bowerbird_refuses_it` (`crates/bowerbird-http/src/relay.rs`); `ui/scripts/words.test.ts`
  - Code: `RelayAddress` (`bowerbird-http/src/relay.rs`), `MetadataClient::relay_document`, `MetadataClient::may_ask`, `MetadataClient::relay_failed` (`bowerbird-http/src/metadata_client.rs`), `Relay::follow` (`bowerbird-metadata/src/relay.rs`), `Watched::saw` (`bowerbird-metadata/src/sources.rs`); `warning::relay_too_old`
- **6.19** A relay answers in one format, its own. One call then brings a whole film or show with every episode order, and one call brings a search. A film or show reads the same as with your own key.
  - A relay never passes on TMDB's or TheTVDB's own answers. The same format answers a TheTVDB link that names a show, and TMDB's list of a show's episodes, which places a special (6.5).
  - A search goes out in lower case, with its spaces collapsed, at most 200 characters long.
  - An answer Bowerbird cannot read counts as the relay failing that call. It is never kept, so the next call asks again.
  - The relay answers in JSON with gzip.
  - A film or show from a relay may be up to 180 days old there, or 30 when it came out in the last 30 days, is still to come or has no date. When TMDB or TheTVDB reports a change to it, the relay drops its copy, and the searches that list it, within about an hour. The next look-up or search brings the change. TMDB reports no change of rating, so a film's rating may be that old.
  - The five months of 6.15 count from the day Bowerbird fetched the film or show, however old it was at the relay.
  - A search result holds its ids, kind, name, year, poster, other names, a show's network and what ranks it. It holds no overview. A search with your own key gives the same.
  - The search bar and a pick list show a result's poster, name and year. Its details come when you open it.
  - An episode holds its season, number, name and air date. It holds no overview.
  - Everything in 6.18 holds for these calls too.
  - Tests: `the_relays_own_answers_read_as_the_own_keys_read_the_same_fixture`, `one_show_refresh_is_one_relay_call`, `an_unknown_id_is_not_found_and_an_answer_that_does_not_read_is_never_kept`, `a_blank_search_asks_nothing_and_a_year_not_of_4_digits_is_left_off` (`crates/bowerbird/src/relay_answers.rs`, against the real relay); `a_search_goes_out_as_the_relay_keys_it`, `each_id_kind_has_its_path` (`crates/bowerbird-metadata/src/relay_format.rs`); `a_search_answer_holds_no_overview`, `an_older_client_reads_a_newer_relays_answer` (`crates/bowerbird-upstream/tests/two_paths.rs`), `a_shows_episodes_hold_no_overview_and_hold_season_number_name_and_air_date` (`crates/bowerbird-relay/tests/shows.rs`), `an_answer_is_kept_by_its_kind_and_its_titles_age`, `a_film_the_feed_names_is_asked_for_again_and_another_is_not`, `a_search_is_asked_again_once_a_feed_names_a_title_it_lists`, `every_record_a_show_is_made_of_drops_it` (`crates/bowerbird-relay/tests/feeds.rs`), `a_show_as_tmdb_lists_it_holds_every_season_tmdb_serves` (`crates/bowerbird-relay/tests/tmdb_shows.rs`), `matching_by_folder_name_still_works_on_a_search_answer` (`crates/bowerbird-metadata/src/pick.rs`)
  - Code: `RelayFormat` (`bowerbird-metadata/src/relay_format.rs`), `Through::format` (`bowerbird-metadata/src/relay.rs`), `MetadataClient::get_read` (`bowerbird-http/src/metadata_client.rs`), `relay::decode`, `relay::decode_search` (`bowerbird-upstream`)
- **6.20** Every call to a relay carries Bowerbird's version and a random install id, in two headers. A call straight to TMDB or TheTVDB never carries the id.
  - Bowerbird makes the id at its first start and keeps it through restarts. The id is tied to nothing about the machine, you or the library.
  - The project's relay counts active installs per day and version, without storing ids. The counts are not public. The relay slows down and refuses no lookup by the id. Only a report an agent sends is stored with it (6.21).
  - An install that is idle, or whose sources do not use the relay, is not counted. A request the relay refuses is not counted either.
  - While the Relay switch is on, Settings > Metadata shows the id, with a Rotate button that makes a new random id at once. The next call to a relay carries the new id, and the relay counts it as a new install. Nothing else changes.
  - Tests: `a_relay_call_names_the_version_and_install_and_a_direct_call_names_no_install` (`crates/bowerbird-http/src/metadata_client.rs`); `the_install_id_is_the_same_on_every_relay_call_and_survives_a_restart` (`crates/bowerbird/src/relay_source.rs`); `rotate_gives_the_next_relay_call_a_new_install_id_and_a_restart_keeps_it` (`crates/bowerbird/src/relay_source.rs`)
  - Code: `InstallId`, `RelayAddress::marked` (`bowerbird-http/src/relay.rs`); `install_id::kept`, `install_id::rotate` (`crates/bowerbird/src/install_id.rs`); `InstallRotate` (`crates/bowerbird/src/system.rs`); `Installs`, `forwarded` (`deploy/relay/worker/installs.ts`), `Sketch` (`deploy/relay/worker/sketch.ts`)
- **6.21** An agent can send the project a report about Bowerbird: how the API or the product could be better, or what its user is unhappy with.
  - A report has six fields, all optional: the feature or page, film or show, what was being done, what happened, what was expected, and free text. At least one must be filled in. The texts together are at most 1,000 characters, and a longer report is refused, not cut.
  - The agent is told to show you the exact text and send it only after you say yes. It is told to leave out personal data, anything about you, your location or your setup, and real titles unless the problem needs one. Bowerbird does not check the text and does not ask you itself.
  - The report goes to the project's relay with Bowerbird's version, the install id and a random id of its own, and nothing else. The relay stores it for 180 days, then deletes it.
  - `feedback.enabled` is on until you turn it off. While it is off, while the Relay switch is off, and while `metadata.relay_url` names another relay, nothing is sent and the agent is told why. Agents are then not told to offer reports. Without the project's relay the switch is locked and says why; the reports already sent stay listed.
  - The relay takes 20 reports a day from one install and 2,000 a day in all. Past that it refuses, and the agent is told why and when to try again. No fault or pause of metadata lookups holds a report back.
  - Settings > Metadata lists every report that went out, newest first, for as long as Activity is kept (`pruning.keep_activity`). One the relay refused, or that could not reach it, is not listed.
  - When no answer comes back, the report is kept and reads No relay answer, and the agent is told to send the same report again. Bowerbird does not send it again by itself. When the agent does, it goes under the same id, so the relay stores it once, and the mark goes. A report the relay confirmed is not sent again. When the relay cannot be reached, the agent is told that this try sent nothing and to send the same report again.
  - Tests: `a_report_goes_to_the_relay_once_and_is_listed_as_sent`, `an_empty_or_too_long_report_is_refused_and_never_sent`, `nothing_is_sent_while_feedback_is_off_or_the_project_relay_is_not_used`, `a_report_the_relay_does_not_take_says_why_and_is_not_kept`, `a_report_without_an_answer_is_listed_and_sent_again_under_its_id`, `a_relay_that_cannot_be_reached_lists_no_new_report` (`crates/bowerbird/src/feedback_sent.rs`); `a_report_goes_while_lookups_are_stopped` (`crates/bowerbird-http/src/metadata_client.rs`); `reports_go_with_activity` (`crates/bowerbird-wants/src/retention.rs`); `deploy/relay/worker/feedback.test.ts`
  - Code: `FeedbackAdd`, `FeedbackList`, `FeedbackSettings` (`crates/bowerbird/src/feedback.rs`); `MetadataClient::send_feedback` (`bowerbird-http/src/metadata_client.rs`); `feedback`, `forget` (`deploy/relay/worker/feedback.ts`); `FeedbackSent` (`ui/src/pages/FeedbackSent.tsx`)

## 7. When things go wrong

- **7.1** Bad releases alone never stop Bowerbird.
  - When a release is to blame, Bowerbird refuses it and does not take it again, unless you clear the refusal with Forget and search (7.11). It tries the next best one, with nothing for you to do.
  - When the release is not to blame, nothing is refused, and the job says what failed. Examples are a full disk and a file Bowerbird may not read. It says so in one plain line, with the system's own text under it. The film or episode stays missing, or keeps the file it has. A feed, or a search you ask for, tries it again. A file that did not fit is also placed again by itself once there is room (5.49).
  - The film or show page lists every release given up on, and why (7.11).
  - Tests: `ten_refusals_in_a_row_and_the_eleventh_is_taken`; `a_part_an_old_build_stopped_after_refusals_goes_back_to_work`; `a_film_it_could_not_place_waits_for_an_ask`; `a_download_bowerbird_cannot_see_refuses_nothing_and_is_placed_once_it_can`; `a_damaged_file_bowerbird_can_read_still_refuses_its_release`; `an_archive_bowerbird_cannot_read_is_not_refused`; `blame_table`
  - Code: `refusal::back_to_work`, `Blame`
- **7.2** A failed upgrade never costs you the file you already have.
  - Tests: `an_upgrade_under_the_same_name_finishes_after_a_crash_at_each_point`; `a_failed_upgrade_under_the_same_name_keeps_the_held_file` (`crates/bowerbird-files/src/placer/placement.rs`); `upgrades_climb_the_levels_to_the_target_and_retire_the_old_file`; `an_upgrade_under_the_same_name_replaces_the_old_file_in_one_rename_or_keeps_it` (`crates/bowerbird-engine/tests/file_safety.rs`)
- **7.3** A request for which nothing acceptable is ever found stays open, and Bowerbird takes a release that fits when a feed brings one (3.2). The request says why its last search took nothing:
  - how many releases there were, and why they were turned down
  - the best of them, and what it lacked
  - each tracker that could not be asked, named once
  - how many trackers were asked, counting only those that answered
  - Tests: `a_search_under_an_unknown_profile_sends_the_part_back_to_missing`; `a_miss_says_how_many_releases_why_and_what_the_best_lacked`; `a_miss_says_how_many_indexers_were_asked`
- **7.4** Bowerbird calls each tracker and metadata source at a limited pace. It calls a tracker no more times a day than you allow, and a restart does not reset that count. A service may be down, refuse its key or ask Bowerbird to slow down. Bowerbird then waits and tries again later. A lasting problem raises one Warning, which says what is wrong and closes when the service works again. After a restart, work in progress picks up where it stopped.
  - Tracker, at once: a tracker raises a Warning when it refuses its key, or when its Adapter no longer understands its site. That Warning always says the latest failure, and stays the same Warning.
  - Tracker, after an hour: a tracker reads Not answering while its feed checks and searches go unanswered. After an hour of that it raises a Warning. An answer that breaks off part way counts as no answer.
  - Tracker, after a day: a tracker that answers every call with 429 or 503 is asking Bowerbird to wait. After a day of that it raises the same Warning. A spent daily quota does not count. The tracker's first real answer closes the Warning.
  - A feed check that meets such a pause has not failed. It reads Waiting, with the time the pause ends.
  - A 4xx error page is an answer, except 408 and 429. A 401 or 403 means a refused key. Any other one means the Adapter no longer understands the site. A 408 or a 5xx page counts as no answer, unless it asks Bowerbird to wait.
  - During a sign-in, a 401 or 403 means a refused password, which Bowerbird holds (3.22).
  - A refused key, token, or user name and password reads Unauthorized everywhere: from a tracker, the download client, Prowlarr, Radarr, Sonarr, Jellyfin or Plex. What the site itself said goes to the log.
  - A browser check in front of a site is not a refused key. It shows as the check it is.
  - A call with no answer reads as one word and the host, such as `connection_closed · tracker.example`. A page shows plain words and the host instead, such as "connection dropped by tracker.example". The other words are `timed_out`, `refused`, `tls_failed` and `dns_failed`. A cause with no word of its own keeps its own text. An answer that cannot be decoded reads `unreadable_body`. The full cause goes to the log. A message an older build stored reads the same way.
  - The download client raises a Warning when it has no address, stops answering, refuses its login, or fails at its own work, like a full disk.
  - Metadata source: a source raises a Warning when it does not answer, refuses, has no key set, or asks Bowerbird to wait.
  - At a start, the download client and each metadata source get time to come up. A first call with no answer is tried again after 5, 10, 20 and 40 seconds, and only then raises a Warning. A refusal, a missing key or a request to wait raises it at once.
  - Tests: the rate limiter's, as for invariant 4 in [docs/invariants-tests.md](docs/invariants-tests.md); `a_script_error_is_failing`; `a_failing_indexer_leaves_the_others_working`; `a_page_failing_the_contract_fails_closed_with_its_reason`; `a_release_waits_out_a_client_that_does_not_answer`; `a_download_the_client_stops_on_its_own_error_waits`; `a_refusing_source_raises_one_warning_that_its_next_answer_closes`; `a_client_down_at_each_call_is_waited_out_and_loses_nothing`; `a_tracker_unanswered_for_an_hour_raises_one_warning_its_first_answer_closes`; `a_tracker_with_no_feed_whose_searches_fail_reads_unanswered`, `a_tracker_that_refuses_every_search_for_a_day_raises_one_warning`, `a_feed_whose_site_asks_for_a_pause_waits_and_warns_after_a_day` (`crates/bowerbird-engine/tests/unanswered.rs`); `a_refused_connection_names_its_cause_but_not_the_key` (`crates/bowerbird-http/src/http_client.rs`), `a_search_cut_mid_body_is_a_failed_call` (`crates/bowerbird-indexers/tests/example_token.rs`), `ui/scripts/words.test.ts`; `a_4xx_page_is_an_answer`; `a_sign_in_steps_4xx_page_is_an_answer`, `a_challenge_page_reads_as_challenge_not_a_refused_key`, `a_sign_in_answered_with_a_challenge_page_stops_as_a_challenge` (`crates/bowerbird-indexers/tests/script_protocol.rs`); `a_link_answering_a_challenge_is_retried_not_refused` (`crates/bowerbird-http/src/http_client.rs`); `a_metadata_source_down_at_a_start_warns_only_after_the_tries` (`crates/bowerbird-engine/tests/metadata_at_start.rs`), `a_refusal_at_start_is_a_warning_at_once`, `only_the_first_call_after_a_start_is_tried_again`, `an_unusable_source_at_start_is_tried_once`, `a_source_asking_to_wait_at_start_is_a_warning_at_once` (`crates/bowerbird-metadata/tests/watched.rs`), `a_first_search_at_a_busy_relay_is_refused_at_once` (`crates/bowerbird/src/relay_source.rs`); `a_client_that_answers_a_moment_after_a_start_raises_no_warning`, `a_client_that_never_answers_after_a_start_is_one_warning_after_the_tries`, `a_refused_login_at_start_is_a_warning_without_the_tries` (`crates/bowerbird-engine/tests/client.rs`), `an_unreadable_list_is_an_answer_marked_down` (`crates/bowerbird-indexers/src/qbittorrent/client.rs`); `an_open_failing_warning_follows_the_latest_failure` (`crates/bowerbird-engine/tests/script_errors.rs`); `a_film_goes_from_wanted_to_placed_across_a_restart`, `a_turned_down_link_marks_the_indexer_failing_until_it_is_removed` (`crates/bowerbird-engine/tests/flow.rs`); `one_warning_follows_the_client_from_off_to_down_to_refused_until_it_answers` (`crates/bowerbird-engine/tests/client.rs`)
  - Code: `Engine::indexer_failed`, `Engine::indexer_worked`, `Engine::tracker_unanswered`, `Engine::tracker_refused`; Fetch's `Unavailable` arm waits; `Watched::watch`, `start::tried`, `Engine::wait_for_client`; `warning::indexer_failing`, `raise_or_reword` (`bowerbird-wants/src/warning.rs`)
- **7.5** When nothing has been found long after a film or episode came out, Bowerbird asks if you still want it. The request stays open until you answer.
  - Long is 180 days unless you change `schedules.ask_if_still_wanted_after`. That time must also have passed since the request was matched, and since you last chose Keep looking.
  - The question goes away by itself if the film or episode turns up.
  - Tests: `a_want_long_out_with_nothing_found_asks_if_still_wanted`; `a_still_wanted_warning_closes_when_it_no_longer_applies`; `a_month_of_finding_nothing_keeps_one_job_per_part`
  - Code: `warning::ask_still_wanted` (`bowerbird-wants/src/warning.rs`); Decide sends the Part back to missing
- **7.6** Open questions and problems are Warnings, listed on Settings > Warnings. While at least one is open and not set aside, Settings in the header shows how many, in red, and opens the Warnings page. With none, Settings opens its first page and shows no number. No other header entry shows a number.
  - You can set a Warning aside without answering it. Its Dismiss does that at once. Dismiss all sets every open Warning aside in one step.
  - A Warning set aside does not count and leaves the list. It returns when its problem comes back, changes or grows. The one about copied files never returns (5.48).
  - The Dismissed tab lists the Warnings set aside. Each one can be restored there.
  - Each Warning has its own row: what it is about, what was found, when it was raised, its answers and its Dismiss. What was found is never empty. For files, it names the first three and says when there are more.
  - Tests: `a_dismissed_warning_shows_again_when_its_problem_changes_or_comes_back`; `a_dismissed_file_gone_shows_again_when_another_file_goes`; `all_open_warnings_are_dismissed_at_once_and_one_is_restored` (`crates/bowerbird-engine/tests/client.rs`)
  - Code: `warning::dismiss`, `warning::raise`, `warning::again` (`bowerbird-wants/src/warning.rs`); `SettingsLink` (`ui/src/App.tsx`), `useOpenWarnings` (`ui/src/pages/Warnings.tsx`); `Warnings`, `WarningLine` (`ui/src/pages/Warnings.tsx`)
- **7.9** The top of every page, under the top menu, shows only hard errors. A hard error means Bowerbird cannot do its work until a person fixes something. Everything else is a Warning (7.6). Each hard error has a line that names what is broken and links to the settings that fix it. When several lead to the same page, only the first shows. During setup the line links to the step that sets the same thing, and to nothing when no step does. Agents read the same list, apart from the Warnings. A page that already shows an error leaves its line out: Downloads for a download client that has an address, Warnings for errors that have a Warning it lists, and setup for a client with no address yet or no tracker on. Dismissing the Warning does not clear the error, so its line then stays on the Warnings page too. Until onboarding is finished, only errors with a Warning or a Config file behind them show. There are five hard errors:
  - The download client is off, does not answer or refuses the sign-in. The line says which. A client that answers but stopped a download is only a Warning.
  - No media path is set, or every one is not loaded (8.4) or is read-only.
  - There are media paths, but none takes films or none takes shows. The line names which.
  - No tracker is on, or every tracker that is on is invalid, failing or not answering. The line says which: no tracker is turned on, or no tracker is working.
  - A Config file does not load, so nothing in it is used. Each such file has its own line, with its name and the reason, and hides no other line. A tracker that is switched off, or whose key is not set yet, gets no such line. While the library's file does not load, the line for no media path is left out, and onboarding does not open again.
  - Tests: `a_working_instance_has_none_whatever_its_warnings`; `nothing_set_is_a_hard_error_with_no_warning`; `the_client_unavailable_is_a_hard_error_naming_its_warning`; `the_client_hard_error_carries_its_warnings_client_state`; `a_hard_error_stands_and_says_so_once_its_warnings_are_dismissed`; `a_client_that_answers_but_stopped_a_download_is_no_hard_error`; `every_media_path_absent_or_read_only_is_a_hard_error`; `every_tracker_on_failing_is_a_hard_error`; `no_tracker_on_and_every_tracker_invalid_are_different_errors`; `an_invalid_tracker_counts_as_on_unless_its_file_says_off`; `a_library_that_does_not_load_is_a_hard_error_beside_the_others`; `a_config_file_of_any_kind_that_does_not_load_is_a_hard_error`; `a_tracker_switched_off_or_with_no_key_yet_is_no_hard_error`; `ui/scripts/banner-lines.test.ts`; `a_library_that_takes_no_shows_loads_with_a_hard_error_naming_them`
  - Code: `hard_errors`, `system_info` (`crates/bowerbird/src/system.rs`); `scan_refusal::absent_by_refusal`; `HardErrors` (`ui/src/hard-errors.tsx`), `App` (`ui/src/App.tsx`)
- **7.10** A Warning shows what you can do about it on its own row.
  - A media path that is not loaded (8.4) offers Scan. When its folder reads but holds none of its files, it offers The files are really gone instead. That asks you to confirm, and then marks them gone.
  - A file that is incomplete, too short or unreadable offers Choose for its film or episode, beside Want it again (8.38).
  - A Warning fixed on another page has a button that opens it. This covers a download client with no address, files not imported, password sign-in, OIDC that allows no one, and a setting that is needed (9.12).
  - The Warning about an unreadable file reads Unreadable, the word its card uses.
  - The page of a film or show shows a gone or incomplete file too. A gone file links to its Warning, and an incomplete one offers Want it again when it can be asked for.
  - Agents get every open Warning about a request's film or show from `warning_list` with `want_id`. That includes a Warning that a file is gone, which names no request itself.
  - With a Warning about a gone or incomplete file, agents also get the open request and its state.
  - Tests: `a_short_file_in_the_library_is_wanted_again_and_replaced_once_placed` (`crates/bowerbird-engine/tests/too_short.rs`); `an_open_wants_deleted_episode_is_fetched_only_once_wanted_again` (`crates/bowerbird-engine/tests/gone_files.rs`)
  - Code: `WarningKind::links_title_want` (`bowerbird-core/src/warning.rs`); `useAnswers`, `nextStep` (`ui/src/pages/Warnings.tsx`); `warningWord` (`ui/src/words.ts`); `ScanButton`, `refusalWords` (`ui/src/scan.tsx`); `TitlePick` (`ui/src/title-pick.tsx`); `ABOUT_TITLE`, `warning::list_page` (`bowerbird-wants/src/warning.rs`); `Drafted` (`ui/src/pages/TitlePage.tsx`)
- **7.11** A Refused list holds only the releases still refused. The page of a film or show has one, and a job has one for itself.
  - On the page of a film or show, Forget and search on a row clears that release, and the request searches. Forget and search again, once you confirm, clears every row and searches.
  - A release refused for several episodes is one row. The row names its episodes as a range, like S01E01–E09. Its Forget and search clears the release for each of them.
  - A release you forgot leaves the list. A release the job placed never reads refused.
  - A job that placed a release after refusals shows its try, like `try 3`, in Activity and in the film's or show's History. Forgotten refusals count as tries.
  - Tests: `a_refusal_forgotten_and_its_release_placed_reads_forgotten` (`crates/bowerbird-engine/tests/download_faults.rs`)
  - Waits on #14: a local run, by hand
  - Code: `job::refusals`, `JobRefusal::forgotten`; `triesLabel` (`ui/src/words.ts`), `Refusals` (`ui/src/pages/Activity.tsx`), `History` (`ui/src/pages/TitleHistory.tsx`); `Refused`, `byRelease` (`ui/src/title-refused.tsx`); `title_clear_refusals`'s `refusal_ids`
- **7.14** Failed means something unexpected happened. A search that takes nothing is no failure. Activity and the film's or show's history say what a search came to:
  - Nothing found: the trackers that answered listed nothing. A request that is still looking reads Nothing found yet.
  - None fits: they listed releases, and none was acceptable. That history then names the closest release, with its quality and size. That release reads In Library when a held file came from it.
  - Failed: no tracker answered, or there was an error. A job that fails later, like a download the client refuses, also reads Failed, with its reason.
  - When one tracker fails and another answers, the search is not Failed. It names the tracker it could not ask. That tracker's own fault shows on its row, and as its Warning (7.4).
  - The page of a missing film shows the word, with the time of its last search below it. The page of a show with a missing episode shows the word after that time. It shows neither when the show was never searched. When its last search took a release or still runs, it shows only the time, and only while an earlier search of a missing episode took nothing. So a job that failed or was canceled never reads Nothing found yet. A search still running is dated no earlier than its job, so Searching never stands beside an older time.
  - Agents get the word as `outcome`, on the job and on the request's last search.
  - A feed whose tracker has spent its daily quota has not failed. It reads Quota spent, with the time of the reset. Searches leave feeds their share of the quota (3.39).
  - A `new_releases` run reads Failed only when it read no feed and at least one feed failed.
  - Tests: `every_reader_gives_one_search_outcome` (`crates/bowerbird-engine/tests/readers_agree.rs`); `a_jobs_outcome_is_one_word`, `the_last_attempt_reads_the_newest_job_not_canceled_or_the_match_try` (`crates/bowerbird-wants/src/want.rs`); `ui/scripts/words.test.ts`; `the_closest_release_says_a_held_file_came_from_it` (`crates/bowerbird-engine/src/decide.rs`); `the_closest_release_is_held_only_when_a_held_file_came_from_it` (`crates/bowerbird-engine/tests/held_miss.rs`); `a_feed_with_its_quota_spent_waits_and_one_that_is_down_failed` (`crates/bowerbird-engine/tests/quota_spent.rs`), `a_feed_poll_fails_only_for_a_feed_that_failed` (`crates/bowerbird/src/schedule_work.rs`); `a_tracker_unanswered_for_an_hour_raises_one_warning_its_first_answer_closes` (`crates/bowerbird-engine/tests/unanswered.rs`)
  - Code: `Missed::outcome` (`bowerbird-core/src/missed.rs`); `want::ended_outcome`, `want::with_last_attempt` (`bowerbird-wants/src/want.rs`); `JobSummary::outcome` (`bowerbird-engine/src/operations.rs`); `jobWord`, `JOB_OUTCOME_LABEL`, `ATTEMPT_OUTCOME_LABEL` (`ui/src/words.ts`); `Engine::poll_feed` (`bowerbird-engine/src/follow.rs`); `polled` (`bowerbird/src/schedule_work.rs`)
- **7.17** A page that reads while Bowerbird restarts waits instead of showing an error. A read may get no answer, or a 502, 503, 504 or bare 404 from a proxy. The page then keeps loading and tries again, up to three times over 12 seconds. After the last try the error shows. An error Bowerbird itself answers shows at once. A write is never tried again.
  - Tests: `ui/scripts/api-retry.test.ts`
  - Code: `retryWait`, `call` (`ui/src/api.ts`); `READ_OPERATIONS` (`ui/src/types.ts`, from each operation's `read_only`)

## 8. Your existing library

- **8.1** A scan reads what is on disk and recognizes films and shows (8.3). It records the files of those in the library, and lists the rest for you to import (8.8). Its HDR and its tracks come from its headers (8.36). Its source, and whether it is a remux, come from its name. What its name does not say comes from Radarr or Sonarr (8.7) or from the release Bowerbird recognizes it as (2.21).

  A file Bowerbird downloads takes its source, and whether it is a remux, from its release. Every file keeps the source it has through scans, renames, moves, later imports and metadata refreshes. A file of another size under the same name is a new file (8.4), so it starts again. A source nothing states stays unknown.

  A file's resolution is that of its picture, whatever its name says. This holds however the file came in: by a scan, by an import from Radarr or Sonarr (8.7), by hand (8.8), by Keep this (8.48) or as a download. Only a file that cannot be read goes by its name. If the name gives no resolution either, the file has none, and Bowerbird keeps the reason. Pages show it in place of the resolution: Disc image, Unreadable format, Cannot open, Unreadable, Empty or Cut short.

  A scan reads a held file's headers only when one of these is true:
  - They were never read.
  - The file's size or modified time changed.
  - An update changed the code that reads headers. The first scan after such an update reads every held file once. After any other update a scan reads none of them again.
  - The last read failed. A failed read is tried once at every later scan, with no limit.
  - The file's record comes from an older version that did not keep a fact Bowerbird keeps now.

  A scan reads all of these files without a pause. A file already read stays read when the scan stops part way. The next scan reads the rest.

  A scan calls a file wrong in these cases. The file's page shows it, and a warning names the file:
  - Unreadable: its headers did not parse at two scans in a row.
  - Cannot open: it did not open at two scans in a row.
  - Empty: it holds no bytes.
  - Cut short: its download never finished. It still gets the HDR its headers state.
  - Too short: a film runs under half its listed running time.
  - Longer: a film runs half again its listed running time or more.

  A Cannot open file still holds its film or episode, so nothing searches for it or replaces it. A permission or mount change makes every file fail to open, and none of them is broken.

  A Longer file also stays and holds its film, and nothing is searched. It is most likely another film under this film's name. Its warning gives both times, such as "1 hr 35 mins instead of 1 hr". The API and MCP give the constant, as `60 min listed, 95 min found`. It is raised when Bowerbird places a file and at every scan. An extended cut stays under the line: Kingdom of Heaven's Director's Cut runs 35% over.

  Every other wrong file counts as missing. While its film or episode is requested, it comes again from a feed, or from a search you ask for (3.2). Any release that fits replaces the file, since it is no copy to better. The one exception is the download the file came from, while the download client still has it (5.8). The file goes only once the new one is in place.

  An episode is never judged too short or Longer.

  A file has one warning, however many scans find it wrong. A warning you dismiss is not raised again while the file stays as it is, unless another file of the same film or show is found wrong. The warning closes when a later scan reads the file fine, or when the file is gone from disk.

  A film with no request shows the wrong file's word as its state, such as Unreadable, instead of In Library.

  A file Bowerbird is placing while the scan runs is left to the placement, which records it once. So is a file it was placing when it stopped.
  - Tests: `every_way_a_file_is_recorded_reads_its_resolution`, `a_files_resolution_is_its_pictures` (`crates/bowerbird-library/src/library_scan.rs`), `a_file_recorded_without_a_resolution_says_why` (`crates/bowerbird-library/src/media_file.rs`); `a_placed_file_keeps_its_releases_source` (`crates/bowerbird-engine/tests/file_safety.rs`), `a_move_on_one_filesystem_renames_the_folder_and_keeps_its_hard_links` (`crates/bowerbird-engine/tests/moving.rs`), `a_later_import_drops_no_source` (`crates/bowerbird-compare/tests/absent.rs`), `a_confirmed_folder_brings_in_everything_that_was_missing_under_it` (`crates/bowerbird-compare/tests/unseen.rs`); `adopts_film_folders_and_lists_the_rest`; `a_want_reuses_the_title_a_scan_adopted`; `an_incomplete_file_raises_one_warning_until_it_is_gone`; `a_short_file_in_the_library_is_wanted_again_and_replaced_once_placed`; `an_unreadable_library_file_is_not_whole_until_a_read_works` (`crates/bowerbird-engine/tests/too_short.rs`); `an_imported_film_that_never_finished_is_fetched_again_under_its_profile_or_the_askers`, `a_canceled_want_leaves_the_broken_files_warning_until_fetched_gone_or_whole` (`crates/bowerbird-engine/tests/fetched_again.rs`); `ui/scripts/words.test.ts`; `a_scan_while_a_file_is_placed_leaves_it_to_the_placement`; `headers_that_state_a_color_prove_hdr_and_silent_ones_leave_the_name` (`crates/bowerbird-engine/tests/held_hdr.rs`); `held_files_are_read_for_their_hdr_once_each`, `a_held_file_whose_read_finds_nothing_is_not_opened_again`, `a_scan_reads_every_held_file_that_needs_its_headers`, `a_scan_stopped_half_way_keeps_what_it_read_and_the_next_reads_the_rest` (`crates/bowerbird-library/src/library_scan.rs`); `a_held_file_is_read_again_only_when_its_size_or_modified_time_changed`, `the_first_scan_by_another_header_reader_reads_every_held_file_once`, `a_new_build_with_the_same_header_reader_reads_no_held_file`, `a_failed_read_is_tried_at_every_scan_and_warns_once_from_the_second`, `a_held_file_that_will_not_open_warns_and_starts_no_search`, `a_file_not_read_says_why_and_one_that_would_not_open_or_parse_is_tried_again`; `every_reader_compares_with_the_held_file_as_it_is_stored` (`crates/bowerbird-engine/tests/held_side.rs`); `paper_harbor_holding_a_95_minute_film_warns_once_and_keeps_it`, `kingdom_of_heaven_directors_cut_35_percent_over_raises_nothing`, `a_film_in_pieces_is_compared_as_its_pieces_together`, `a_film_bowerbird_places_58_percent_over_warns_at_placement` (`crates/bowerbird-engine/tests/too_long.rs`), `half_again_or_more_is_longer`; `a_restart_while_unpacking_verifying_or_placing_places_the_episode_once` (`crates/bowerbird-engine/tests/restarts.rs`); `a_scan_takes_an_episodes_hdr_from_its_headers_and_first_frame_else_from_its_name` (`crates/bowerbird-engine/tests/held_hdr.rs`)
- **8.2** A scan runs on its schedule, when you ask for one, and when you add a media path or change its path. Then only that media path is scanned, and that scan searches for nothing (8.8). A media path added in setup is scanned at once too, beside the import from Radarr and Sonarr. One never scanned when Bowerbird starts is scanned then. One that is not loaded is also scanned as 8.4 says.

  A change to the tags of the media paths, what they take or their order starts nothing. No change to the media paths starts a search or reads a feed. A request that no media path took until then may search as usual, now that one does.

  A scan never writes to the library. A new file of a film or show in the library joins it. Any other waits on the Import tab (8.8).

  Each media path's scan is one Task (8.43), and scans of different media paths run at the same time. A scan you ask for answers at once and goes on in the background. Asked for again while it waits or runs, it starts nothing. Setup's Scan step (8.12) and a media path just added each ask for its first scan, and it runs once. Each media path shows its last scan when that scan ends. While one runs, `media_path_list` and the live updates say how many video files it found. Once it has listed every folder, they also say how many of them it is done with.

  A scan that finds no file missing takes files in a few hundred at a time, so pages answer in between. A scan stopped part way keeps what it took in. The next scan takes in the rest.
  - Tests: `run_now_does_the_work_each_schedule_names`; `library_scan_queues_a_scan_task_per_media_path_and_answers_before_it_runs` (`crates/bowerbird-engine/tests/bulk_tasks.rs`); `the_library_is_scanned_when_onboarding_timed_it`; `what_a_person_settles_stays_settled`; `a_media_path_added_is_scanned_at_once`, `a_start_scans_a_media_path_never_scanned`, `an_added_media_path_scanned_while_it_is_probed_is_scanned_once`, `only_an_added_or_moved_media_path_is_scanned_and_nothing_is_searched` (`crates/bowerbird-engine/tests/library_changes.rs`); `adopts_film_folders_and_lists_the_rest`; `a_scan_lists_what_no_title_has_and_takes_in_what_one_has`; `a_scan_an_upgrade_and_a_removal_change_only_their_own_files`; `each_chunk_is_committed_before_the_next`, `a_scan_stopped_between_chunks_leaves_the_rest_to_the_next`, `a_scan_counts_the_files_it_is_done_with_against_all_it_found`, `a_file_an_upgrade_replaced_during_a_chunked_scan_is_not_adopted_again` (`crates/bowerbird-library/src/library_scan.rs`)
- **8.3** A scan recognizes a film from its folder and file names. If those are not enough, Bowerbird reads the tags inside the file, or a .nfo file beside it. A film needs a year from one of these. A metadata service's id in a folder's name names that film or show outright.

  A film is not taken in from a media path that takes only shows (5.31).

  A scan lists what it cannot recognize on the Import tab, each with its reason (8.27). For example, a folder reads Titles below when it has no video of its own but its folders hold a video, a disc or a season. This happens when a media path is set one level too high.
  - Tests: `identifies_films_on_disk`; `reads_show_folders`; `reads_an_nfo`; `identifies_films_by_what_they_carry`; `a_film_its_name_cannot_place_is_placed_by_what_it_carries`; `adopts_film_folders_and_lists_the_rest`; `an_id_in_a_folder_name_is_its_own_title`; `a_plain_folder_never_joins_the_title_of_an_id_folder`; `a_named_or_tagged_film_in_a_shows_media_path_is_outside_a_show_folder`; `a_loose_video_in_a_shows_media_path_is_outside_a_show_folder`; `a_folder_of_title_folders_is_listed_as_titles_below`
  - Code: the Import tab (`ui/src/import-screen.tsx`) calls `library_adopt` and `library_ignore`; `below`, `looks_like_show` (`crates/bowerbird-library/src/library_scan.rs`)
- **8.4** When a scan finds a file gone, it asks if you want the file again or want the film or show removed. It is not downloaded again until you answer; 3.3 says what happens to the other files. Until then, a request that covers the file reads Missing instead of In Library.

  These files are not gone, or are new:
  - A file that was moved or renamed keeps its record.
  - A file of another size under the same name is taken in as a new file.
  - A file put back where an upgrade deleted one is also new.

  A media path whose disk is not mounted is a mistake, never a deletion. A media path is loaded when its folder reads and at least one media file recorded there is on the disk. One with nothing recorded is loaded when its folder reads. It does not matter how many of the files are gone, while one is left. A file of a film or episode that Sonarr or Radarr replaced on the same media path counts as left. [What happens while a disk is not mounted](docs/unmounted-disk.html) shows it all.

  While a media path is not loaded, the other media paths work as usual, and on this one:
  - A scan marks nothing gone. Its files read not found beside their film or show, unless the folder is there but cannot be read.
  - Nothing is placed, moved or deleted there. This is checked again right before a new file takes its final name.
  - No download starts for its films and shows. A search you ask for is refused, and a request reads Not loaded.
  - A download that was already running finishes and waits. It keeps seeding, and is neither failed nor refused.
  - You get one warning, Media path not loaded, which names the media path.

  Only a scan looks at it again. One runs when Bowerbird starts, once it has created the missing folder of a media path that never held a file. One runs when the schedule `library_scan` is due (every 6 hours by default), and when you press Scan in the Library or on the warning. One also runs at once when the folder reads but none of its files is found, since they may have new names. When the scan finds the media path loaded, the warning closes and the downloads that waited are placed. Each film or show that a release was passed over for is marked `search_again`, and that schedule searches for it (5.47).

  When the folder reads and none of its files is there, the warning shows The files are really gone in place of Scan. If you really deleted every file, it marks them gone. Any smaller number needs no answer.

  An answer that a media path is loaded stands for 30 seconds, and for an hour when a download is to start. So a sleeping disk is not woken to start one. While every media path is loaded and nothing asks, no disk is read for this.

  A file moved out of a media path that is now empty is not taken in twice. It keeps its record once you answer The files are really gone.
  - Tests: `a_deleted_file_raises_a_warning_and_is_not_wanted_again`; `a_removed_title_stays_removed`; `an_absent_media_path_is_refused_and_an_empty_one_with_nothing_recorded_is_not`; `deleting_nine_of_ten_is_marked_gone_and_deleting_all_waits_for_a_person`; `a_done_films_deleted_file_is_done_once_put_back_and_fetched_once_wanted_again`; `an_open_wants_deleted_episode_is_fetched_only_once_wanted_again`; `a_film_with_no_want_is_never_searched_before_or_after_its_file_goes` (`crates/bowerbird-engine/tests/gone_files.rs`); `a_done_shows_deleted_episode_reads_missing_until_removed`; `a_gone_part_counts_as_missing_and_keeps_its_want_from_done`; `a_moved_or_renamed_file_keeps_its_record`; `what_is_not_the_same_file_is_gone_and_a_gone_one_found_comes_back`; `a_file_moved_out_of_an_emptied_media_path_is_not_recorded_twice`; `an_outside_upgrade_is_not_refused_as_unmounted`; `a_new_file_for_another_part_does_not_show_the_disk_is_there` (`crates/bowerbird-engine/tests/moved_files.rs`); `only_the_same_piece_in_the_same_media_path_stands_in_for_a_gone_piece` (`crates/bowerbird-library/src/library_scan.rs`); `a_media_path_is_loaded_while_one_recorded_file_is_on_disk`, `a_healthy_media_path_costs_one_existence_check` (`crates/bowerbird-library/src/absent.rs`); `a_refusal_an_older_build_kept_still_reads` (`crates/bowerbird-library/src/scan_refusal.rs`); `a_finished_download_waits_for_the_disk_and_is_placed_once_it_is_back`, `a_disk_that_goes_while_a_file_is_placed_gives_it_no_final_name`, `a_title_passed_over_is_searched_again_once_its_disk_is_back`, `a_disk_is_looked_at_only_when_an_answer_is_needed`, `a_library_really_deleted_waits_for_a_person_to_say_so`, `a_film_placed_right_after_an_upgrade_is_copied_once` (`crates/bowerbird-engine/tests/unmounted_disk.rs`); `a_start_creates_a_missing_folder_before_it_scans_it` (`crates/bowerbird-engine/tests/library_changes.rs`); `a_refused_scan_counts_missing_files_not_found_until_a_scan_settles_them`; `a_missing_media_path_counts_its_files_not_found`; `a_file_replaced_at_its_path_is_a_new_file`; `a_file_renamed_to_a_replaced_files_path_keeps_its_record`; `a_file_put_back_where_an_upgrade_deleted_one_is_new` (`crates/bowerbird-engine/tests/file_safety.rs`)
  - Code: `moved::follow` follows moved files first; `library_scan` marks the rest gone, the Part skipped, and raises `file_gone`; `PartActivity::gone` reads Missing; `Looks` (`bowerbird-library/src/absent.rs`), `Engine::look`, `Engine::scan_not_loaded` (`bowerbird-engine/src/loaded.rs`)
- **8.5** Bowerbird changes or deletes a file in the library in only six cases:
  - A better release, or one you ask for, replaces it once the new file is in place.
  - You remove its film or show, while `storage.delete_files_of_removed_titles` is on. This setting is on by default, and a value you save wins.
  - You move its film or show with Move to (8.33).
  - A film or episode has two files and you keep the other one with Keep this (8.48).
  - You delete the files of a season you no longer want (1.41).
  - Cleanup deletes what is approved when room is needed (5.56).

  In Shadow only the first can happen, when a download added while Active finishes (5.11). The next four are refused when they would move or delete a file, and Cleanup deletes nothing.

  Bowerbird deletes nothing on a media path that is not loaded (8.4). It keeps a file it cannot prove is that film's or episode's own, and points it out to you. It also keeps a file another film or show uses.

  An upgrade deletes only the file its film or episode holds. A video put beside a held file is not taken as a second copy, by a scan or by an import. It is listed as Duplicate file, beside the held file, and you choose which to keep (8.48). This also goes for a copy in a folder named as a release, such as a season's download. A hard link of a held file is that same file, so it is not listed. An older build could record a second copy that you matched by hand. The next scan lists it too, and an upgrade before that scan leaves it on disk and lists it. The same holds for a gone file that comes back after its film or episode took another. It also holds for a film's old pieces put back beside its new ones. Only a file put back where an upgrade deleted one (8.4) is recorded beside the held file, and the next upgrade leaves it on disk.

  A file with two episodes may arrive while one of them has its own file. The double file is taken for that episode once its own file goes.

  A removal does only what you were shown. If the setting changes before you confirm, nothing is removed and you are told. In Shadow, a removal that would delete videos is refused, and one that keeps them goes ahead.
  - Tests: every test in `crates/bowerbird-engine/tests/file_safety.rs`, among them `an_apply_refuses_when_deleting_changed_since_its_plan`; `old_pieces_put_back_beside_new_pieces_survive_an_upgrade`; `a_film_in_pieces_that_went_comes_back_whole` and `a_piece_that_went_alone_comes_back` (`crates/bowerbird-library/src/library_scan.rs`); `a_rescan_keeps_sonarrs_word_on_a_double_episode` (`crates/bowerbird-compare/src/import/import_item.rs`); `canceling_leaves_the_library_alone`; `a_removed_titles_files_are_deleted_until_a_save_turns_it_off` (`crates/bowerbird-engine/tests/saved_settings.rs`); `adding_a_folder_and_its_first_scan_change_no_file_in_it`; `an_upgrade_replaces_a_moved_file_where_it_is_now`; `a_video_dropped_beside_a_held_file_survives_its_upgrade`, `a_double_episode_is_recorded_only_for_an_episode_that_holds_no_file`, `removing_a_title_deletes_only_its_videos_and_only_when_set_to` (`crates/bowerbird-engine/tests/file_safety.rs`); `in_shadow_only_a_removal_that_deletes_files_is_refused` (`crates/bowerbird-engine/tests/shadow_read_only.rs`); `in_shadow_a_save_refuses_a_move_and_a_deletion` (`crates/bowerbird-engine/tests/title_update.rs`); `a_hard_link_of_a_held_file_is_not_listed_and_a_copy_is_a_second_copy`, `a_listed_hard_link_leaves_the_list_once_its_file_is_held` (`crates/bowerbird-library/src/library_scan.rs`)
  - Code: `same_file::held_elsewhere`, `media_file::release_title`; `Engine::remove_title` (`delete_files_of_removed_titles`), `want::cancel_in`, `media_file::holds`, `Adoption::revive` and `Adoption::fill_freed` (`bowerbird-library/src/media_file.rs`)
- **8.6** Bowerbird looks up the films and shows it holds on the metadata source, in the background. So they get tags and a poster without anyone asking. Each has one `title.lookup` Task until it is matched or waits for your pick. For what a scan or an import brought it is a background Task, so no page shows it (8.43). A folder you match on the Import tab is one you asked for, so its Task shows. So does the Task of an imported film or show that you or an agent then ask for by itself. They go one at a time, at most one a second, oldest first. A restart drops none. A film or show you ask for does not wait behind them.

  The lookup uses the folder's name. When that finds nothing, or only a near match, the lookup also tries the name the files give. An exact match by the files' name wins over a near match by the folder's.

  Bowerbird waits for you to pick on the Import tab when:
  - The name fits several films or shows.
  - A near match lacks episodes that are on disk. A few episodes from seasons after the last one it lists do not count. Those are pointed out instead.
  - The folder's near match and the files' near match differ.
  - The folder's name finds nothing, and its files give several names.

  There is one exception. When several share the exact name and year, and the files do not decide, Bowerbird takes the one the source lists first.

  A film or show with no match is looked up again an hour later. Each miss doubles the wait, up to a day. A scan does not start such a lookup.
  - Tests: every test in `crates/bowerbird-engine/tests/adopted.rs`; `only_what_came_in_bulk_is_looked_up_in_the_background`, `first_look_ups_go_one_a_second_before_refreshes`, `an_imported_film_asked_for_by_itself_is_an_ordinary_ask`, `a_film_asked_for_again_is_looked_up_at_once`, `an_import_that_runs_again_leaves_a_look_up_as_it_is`, `a_source_that_is_back_ends_the_wait_of_every_look_up_that_failed`, `run_now_adds_nothing_to_the_wait`, `a_miss_waits_in_its_task_through_a_restart`, `a_canceled_look_up_comes_back_a_day_later`, `look_ups_never_take_every_place` (`crates/bowerbird-engine/tests/first_lookup.rs`); `a_recorded_miss_is_asked_again_when_its_wait_ends_not_at_a_scan`, `a_recorded_miss_joins_the_film_held_without_a_file`, `a_recorded_miss_of_a_film_held_with_its_own_file_stays_apart_under_one_not_merged`
- **8.7** At setup, or whenever you ask, an import reads what a Radarr and a Sonarr hold. In Shadow, Bowerbird repeats the import on its own (8.15). An import never changes anything in Radarr or Sonarr. Only setup keeps the address and key you typed (8.12).

  Connect in setup asks each app only for its lists and brings nothing in, so a large library answers at once. It counts films or shows, and those monitored and locked. It lists each quality profile in use and the profile its films or shows take here. The name decides that. A 4K name takes 2160p-compressed, or 2160p-lossless when it also says disc, Bluray or remux. A 1080p name that says one of those takes 1080p-lossless. A name with no resolution takes 2160p-lossless when it says remux, and 2160p-compressed when it says only disc or Bluray. HD and SD count as a resolution. Any other takes 1080p-compressed. You can change each one before Next, and later imports in Shadow keep your choice.

  Connect in setup also lists the rules each app gives its tags by. Each says what it tests and which tags it adds, and has a tick. Next saves each ticked one as an automation (5.52), after those already there and before the app's films or shows come in. A rule that tests a quality profile, a root folder, what is monitored or the length is listed with that reason and cannot be ticked. So is one that no single form can say. A rule that adds no tag is left out of the list. A second setup keeps what you changed in an automation since, and a rule you left out with Next stays without a tick. An import by itself changes no rule.

  Connect in setup also lists each app's names for folders and files, with what each becomes here (5.5) and a tick. A part Bowerbird has no value for is left out of the name and listed under it, and so is the id of another service that Bowerbird's own id replaces. The names for daily and anime episodes go into the rules for shows tagged `daily` and `anime`. Next saves the ticked ones, before the app's films or shows come in. A name is not ticked at first when you set another one here, or when you left it out with Next before. A name that cannot be written here is listed with the reason and an example of the name used instead, and has no tick. So are what stands for a colon, what stands for another character a file name cannot hold, and how a file of several episodes is numbered, when the app does not do as Bowerbird does. An import by itself changes no name.

  Connect in setup also lists the lists each app adds from (1.43), each with its kind and a tick. Next saves the ticked ones. An import by itself brings no list.
  - A list of a kind Bowerbird does not read is named with that reason and has no tick. An IMDb list also says to add it on MDBList.
  - A list both apps follow becomes one list, with the tags of both. When the two would take different profiles, Next is refused and names both lists.
  - Every list adds both films and shows here. The `?` at the head of the table says so.
  - The folder a list saves to in the app is not brought over. The line of each list names that folder and says so, and its `?` says what to use. Where its films and shows go here is set by an automation with a condition on the list (5.50): it gives them a tag, and the tag picks the media path (5.31).
  - A list you left out with Next stays without a tick when you come back. Tick it and press Next, and it comes in. You do not type the key again.
  - A list comes in off when the app did not add from it by itself, or took only some seasons of a show. A Trakt list comes in off until you give it a Client ID.
  - A film or show you kept off the lists of an app is asked for by no list here. You can still ask for it.

  What comes in:
  - The same films and shows, with their files where they lie. Bowerbird reads each new file's headers as it comes in (8.1).
  - What they know of a file, where its own name and headers do not say it: its source, its resolution, whether it is a remux, and its codecs and an upscale, as the release name says.
  - The release they downloaded a file as, with its tracker and the date. The file's page shows them, and the tracker's points then count for the file. The tracker stays empty when it is not one of yours here. The next import after you add it fills it in.
  - A request for each film or show they monitor, held or not, covering what they monitor. A season they monitor only in part is not requested (1.3).
  - A film or show already requested here adds what they monitor, unless you canceled the request.
  - Their tags, but not one you removed here.
  - What they do not monitor comes in Locked, not ticked, or not at all (8.20).
  - A file they list that is gone from a mounted media path is missing, so it is requested.

  Each import also fills this in for files already in the library. It changes no file on disk, and nothing on a file that Bowerbird downloaded. A file whose size differs from the one they list takes nothing. A file they did not download has no release, tracker or date. They also call a file HDTV when they do not know its source, so HDTV gives a file its resolution and no source. When their history does not answer, the import goes on, and the next one reads it again.

  An import starts no search, at setup, by hand or in Shadow. What is missing comes as 3.2 says. Better files come from the feeds, or when you ask (3.3).

  One kind of show is skipped, and the import lists it as ended. Sonarr reads it as ended, they monitor only its new episodes, and no file of it is here. No new episode will come. An ended show with a file here is requested and reads In Library.

  A film or show whose profile here was removed, or that has none there, takes the import's own profile. The film or show goes to the media path that matches the folder they kept it in, or the one you chose for that folder. A file under a folder you chose one for is looked for at the same place in that media path. Later imports in Shadow keep your choice.

  The folders and profiles you choose in setup are kept as soon as you go on, also when you go on without an import. Shadow's own imports use them, and Connect shows them again.

  What Radarr or Sonarr says a file is wins over what a scan guessed, its episode included. An episode a scan guessed from a bare number or an air date is removed once its file moves to the right one.

  What you decided stays: a file you identified by hand, a profile or tag you changed, a request you canceled, a film or show you removed. A film or show an older version set Locked with no profile stays so and is not requested.

  A file outside every media path is counted and listed. It is never moved, and nothing requests it again.

  In setup, an import may run before there is a media path. It then reads everything and brings in only the films and shows. Their files and requests follow once the media paths are saved.

  Radarr and Sonarr may see the same disk at another path. An import in setup looks for that before any file comes in. A folder of theirs is unseen when it holds files of at least two films or shows and none of those files is found here. The highest such folder counts, from the root folder down to the one that holds the film's or show's own folder. While a folder is unseen, the import waits and brings no file in. For each one, you say which folder here is the same, or leave its files out. A mark beside the folder shows its check, as in 8.10, and why it is refused stands under it. Next keeps the answers and looks again. Once no folder is unseen, the import goes on by itself.

  In setup, an import that has read Radarr and Sonarr is kept until all of it is in. A restart looks on disk again and asks nothing twice. The folders and what you answered are there again. What you typed or ticked and did not confirm with Next is not. With a media path and no folder unseen, the import goes on by itself. Once setup has ended, it goes on as soon as there is a media path. Your next import takes the place of the one kept. A restart before both are read stops the import, and you start it again.

  Bowerbird suggests the folder here when its files prove it. It looks for the films' and shows' own folders by name, up to three folders deep in each mounted media path. A suggestion needs all of this:
  - Files of at least two films or shows, and of more than half of those in the folder, are there at the same place and the same size.
  - None of the files there has another size.
  - None of the files there belongs to another film or show, and none is also in the suggestion for another folder.
  - No other folder has as many of the files.

  A suggestion is never used until you confirm it. A folder you type is checked the same way, and shows how many files it has and how many have another size. It must be a media path or a folder in one. It is refused when it has none of the files, when at least as many have another size as the same size, or when another film or show has files there. A refused folder changes nothing.

  A folder you confirm is kept, so later imports look there too. A folder you left out stays left out in Shadow's own imports, and an import you start asks again. Its files count as they do without this check. A folder with files of one film or show only is not asked about. An import after setup never waits and suggests nothing: files at a path it does not see count as outside every media path.

  A media path may look unmounted during an import: its folder is missing, unreadable or empty. The files Radarr or Sonarr list there then count as held, so the import requests none of them. It counts them as not loaded and raises the warning a scan raises (8.4). Once the media path is back, the next import takes the files in as usual.
  - Tests: `a_list_left_out_comes_in_later_from_the_saved_connection`, `an_import_brings_the_ticked_lists_and_one_both_follow_once`, `what_their_lists_were_kept_from_no_list_here_asks_for` (`crates/bowerbird/src/followed_lists.rs`), `their_names_become_formats`, `a_name_that_cannot_be_written_is_left_out_with_its_reason`, `an_id_of_another_service_is_told_apart`, `what_stands_for_a_character_is_told_where_it_differs` (`crates/bowerbird-compare/src/import/source_name.rs`); `ui/scripts/naming.test.ts`; `their_tests_become_conditions`, `a_rule_that_cannot_be_said_is_left_out_with_its_reason` (`crates/bowerbird-compare/src/import/source_automation.rs`); `ui/scripts/conditions.test.ts`; `a_bare_named_file_takes_what_the_source_knows_of_it`, `an_import_goes_on_without_the_history` (`crates/bowerbird-compare/tests/absent.rs`); `the_next_import_fills_what_a_held_files_name_does_not_say`, `a_file_of_another_size_takes_nothing_from_the_source` (`crates/bowerbird-compare/src/import/import_item.rs`); `their_indexer_is_one_tracker_of_ours_or_none` (`crates/bowerbird-compare/src/compare_list.rs`); `a_confirmed_folder_brings_in_everything_that_was_missing_under_it` (`crates/bowerbird-compare/tests/unseen.rs`); `an_import_brings_in_what_they_hold_and_changes_nothing_else`; the tests of crates/bowerbird-compare/src/import, among them `a_monitored_films_file_gone_from_a_mounted_media_path_is_wanted`, `each_monitored_item_gets_its_one_want`, `an_import_names_the_title_a_scan_made_for_its_files`, `an_import_moves_files_a_scan_put_on_another_show`, `a_quality_profiles_name_says_its_profile`, `a_confirmed_profile_wins_over_the_name_while_it_exists`, `a_file_under_a_named_root_folder_lies_at_the_same_place_here`, `a_later_import_takes_the_media_path_confirmed_for_a_root_folder`, `a_folder_is_unseen_when_no_file_of_two_titles_in_it_is_found`, `a_name_whose_profile_is_not_here_takes_the_default`, `a_film_in_a_root_folder_is_picked_for_its_media_path_and_gains_no_tag`, `an_import_widens_a_done_want_and_leaves_a_canceled_one` and `an_import_leaves_a_removed_title_removed`; `a_confirmed_folder_brings_in_everything_that_was_missing_under_it`; `a_folder_is_suggested_only_when_its_files_prove_it`; `a_typed_folder_is_checked_before_it_is_taken`; `a_folder_with_another_titles_files_is_refused`; `two_folders_never_take_the_same_files`; `a_folder_set_aside_stops_nothing_until_a_person_imports_again`; `an_import_after_setup_asks_about_no_folder`; `a_restart_keeps_what_an_import_waits_for`; `a_restart_finishes_an_import_whose_folders_are_answered`; `with_no_media_path_titles_come_first_and_their_files_once_there_is_one`; `a_check_counts_from_the_lists_alone`; `what_setup_read_is_shown_again_once_it_is_in`; `the_hourly_import_gives_a_new_film_its_want_and_keeps_a_persons_changes`, `what_setup_picked_without_an_import_is_what_shadow_imports_by` (`crates/bowerbird-compare/tests/poller.rs`); `setup_turned_to_shadow_keeps_its_mode_and_connection_after_the_restart`; `an_imported_ended_complete_show_reads_done_after_its_match`; `an_import_keeps_a_persons_locked`; `an_import_keeps_its_own_locked_when_the_source_starts_to_monitor`; `an_import_keeps_a_profile_a_person_gave_a_scanned_title`; `an_import_keeps_a_cancel_on_a_scanned_title`; `an_import_keeps_a_tag_removed_from_a_scanned_title`; `an_import_leaves_a_removed_scanned_title_removed`; `sonarrs_episode_wins_over_the_scans_on_the_same_show`; `two_files_the_scan_read_swapped_take_sonarrs_episodes`; `the_episode_a_scan_wrongly_held_reads_missing`; `a_want_the_move_completes_is_done`; `an_import_leaves_a_file_a_person_placed_by_hand`; `only_an_episode_a_person_names_is_by_hand`; `a_move_leaves_no_empty_seasonless_part`; `a_seasonless_part_that_still_holds_a_file_stays`; `only_a_seasonless_part_nothing_names_is_deleted` in crates/bowerbird-wants/src/want.rs; `an_ended_show_asking_only_new_episodes_with_no_file_is_skipped`, `an_ended_show_asking_nothing_reads_nothing_wanted`, `an_ended_show_asking_only_new_episodes_holding_files_reads_done`, `a_running_show_asking_only_new_episodes_with_no_file_is_imported`, `shows_map_to_scopes_and_files`; `an_import_while_a_media_path_is_not_mounted_wants_nothing_held_there`; `once_the_media_path_is_back_the_usual_rules_apply`; `a_mounted_media_path_missing_one_file_is_not_unmounted`; `an_import_while_unmounted_does_not_set_a_monitored_show_never_to_upgrade`; `an_import_that_finds_no_file_does_not_set_a_monitored_film_never_to_upgrade`; `a_held_show_is_locked_only_when_the_source_monitors_nothing_of_it`
  - Code: `source_quality::stated`, `Arr::grabs`, `import_item::want_scope`, `import_item::adopt` (`bowerbird_compare::import`), `media_file::fill_stated`, `media_file::fill_grabbed`, `want::widen_in`, `want::delete_seasonless_guess`; `MediaPaths::absent`, `Located::left_out`, `import_item` (`bowerbird_compare::import`); `Listed::profiles`, `SourceProfile::mapped`; `unseen::Looked`, `import_folder_check`, `import_rescan`; `Importer::resume`, `waiting::Kept`
- **8.8** A film or show found on disk joins the library only when you import it. Until then it waits on the Import tab, and one warning says how many wait. The warning comes back when more are found.

  The Import tab lists each film's file and each show's folder, with the match Bowerbird suggests and a profile. The profile starts on your default. A match is sure when it is the only one with that name and year, or when an id in the folder's name gives it. A row with one match starts ticked, also when that match is Unsure. A row with several matches or none becomes ticked when you choose its film or show. A row you unticked yourself stays unticked when you change its match. A film the library has a file of starts unticked, and so does an episode. So does a show's folder when the library has a file of every episode in it, unless its files are named by air date or absolute number. Such a row reads Already in the Library and names the held file, or the folder of a show's files. If you tick it, the import lists it as Duplicate file (8.5). A show opens to its seasons, where you choose which ones are wanted, and whether New episodes is on. Until the show is looked up, only the seasons on disk are listed, and their ticks cannot be changed.

  A show can lie in more than one folder, with a row for each. Importing them requests the seasons of every row together, in one import or later. It keeps the profile of the first. New episodes is on when any of the rows has it on. A request you made or changed yourself, or that came from Radarr or Sonarr, keeps what it asks for. So does a canceled one.

  Import takes in every ticked row, and ignores the other rows that can be imported. Rows that cannot be imported stay. You can import none. An ignored file or folder is listed again when it is renamed, or when an agent takes the ignore back (8.27). A row that fails stays, with the reason.

  A scan may list a file whose film or show an import from Radarr or Sonarr then brings in. That import judges it again as it ends, so the file joins that film or show or is listed as Duplicate file.

  No row moves while matches are looked up: each changes in its place. When you open the list or filter it, and once when the first matches are all in, it is put in order: rows with a match, then rows with several matches or none, then what cannot be imported. A file found later joins at the end of the rows that can be imported, or of those that cannot.

  An import requests what it takes in, under the row's profile:
  - A film's request is done at once, unless its file is off target (3.3).
  - A season with a file on disk starts ticked, the specials like any other season. It is wanted whole, so its missing episodes are missing.
  - A season with no file is wanted only when you tick it.
  - New episodes starts on. If you take out a season still airing, it turns off too (1.3).

  Neither a scan nor an import starts a search. A feed can bring what is missing, or a better file.
  - Tests: `a_scan_lists_what_no_title_has_and_takes_in_what_one_has`, `an_import_takes_its_files_off_the_list`, `one_warning_names_what_is_not_imported` (`crates/bowerbird-library/src/library_scan.rs`); `what_a_scan_listed_is_judged_again_once_an_import_made_its_title`, `a_scan_lists_no_show_as_new_that_an_import_made_while_it_ran` (`crates/bowerbird-library/src/library_scan.rs`); `a_second_copy_a_person_names_is_listed_and_survives_the_upgrade`, `a_second_copy_recorded_by_an_older_build_is_never_deleted_by_an_upgrade` (`crates/bowerbird-engine/tests/file_safety.rs`); `an_imported_film_is_never_searched_and_a_feed_upgrades_it`, `an_imported_show_wants_whole_each_season_it_has_a_file_of`, `an_imported_show_wants_the_seasons_a_person_chose`, `a_show_found_in_two_folders_wants_the_seasons_of_both` (`crates/bowerbird-engine/tests/gone_files.rs`); `only_one_exact_result_fits_for_sure` (`crates/bowerbird-metadata/src/pick.rs`); "a row with one match starts ticked, sure or not; several or none do not", "a match a person gives ticks the row, unless they unticked it by hand", "a row the Library holds already starts unticked, and a person's tick stands", "a show's folder is held only when each episode in it is", "no row moves as matches arrive, a new one goes to the end, and another view puts those that wait first", "each season on disk starts wanted, the specials like any other, and one with no file does not", "a person's seasons and New episodes are what the import asks for" (`ui/scripts/import-rows.test.ts`)
  - Code: `unmatched::warn_not_imported`; `want::imported_scope`; `pick::fit`; `ImportScreen` (`ui/src/import-screen.tsx`)
- **8.9** A film stored as several numbered files (cd1, cd2) counts as one copy only when it is clearly one film cut in pieces. An upgrade then replaces all of them.

  New pieces that take the old pieces' names replace them all, or none. If one new piece cannot be placed, every old piece stays as it was. The same holds when an old piece changed or went since the check.

  When the files are not clearly one film, the largest file is the film. An upgrade never deletes the others. It points them out for you to decide.
  - Tests: `a_numbered_set_is_one_film_only_when_certain`; `a_film_in_pieces_is_one_part_holding_every_piece`; `a_part_2_film_on_two_discs_is_joined`; `films_numbered_by_part_are_not_joined_and_an_old_join_is_split`; `a_scanned_film_in_pieces_is_upgraded_whole`; `a_scanned_set_not_clearly_one_film_keeps_its_other_film_at_an_upgrade`; `an_upgrade_beside_a_second_film_leaves_it_and_warns`; `an_upgrade_in_pieces_under_the_same_names_replaces_both_or_neither` (`crates/bowerbird-engine/tests/pieces.rs`)
  - Code: `media_file::holds` (`bowerbird-library/src/media_file.rs`); `Engine::replace_pieces`, `guard::replace_all`; `job::apply` (a piece does not retire the old row at another piece's path)
- **8.10** A media path's folder must exist and be readable when you add or move it. It may not lie inside another media path, or overlap one of Bowerbird's own folders. A save that breaks this is refused. The refusal stands under the folder's path. It names the folder in the way and says to use a folder apart from it.

  The dialog that adds or edits a media path checks a typed folder before the save. A mark beside the folder shows the result: a spinner while it is checked, a check when it can be used, or a cross. The reason stands in words under the field, an overlap too. Add Media path and Save wait until the folder is found and overlaps nothing. Next in setup looks at every media path's folder again and goes on only then. The check writes nothing in a folder that overlaps. A media path you are moving does not count as overlapping itself. The other media paths count as you have edited them, saved or not.

  A media path's folder can be typed, or picked from the server's folders with Browse. Browse shows the folders in columns, from the server's top-level folders down. A click on a folder selects it and lists the folders in it. The button names the selected folder and takes it. With none selected the button is off, since the top itself, `/`, cannot be a media path or a download folder. Browse opens at the folder in the field. When that is not there, it names the missing folder and opens at the nearest folder above it. With an empty field it opens at the top. It lists folders only, never files, and leaves out Bowerbird's own folders, such as `/state`, and the system's own folders at the top, such as `/proc` and `/etc`. A folder Bowerbird may not read says so and cannot be picked.

  A media path that comes to overlap later is not scanned, and nothing in it is written or deleted.

  A media path and the folder downloads are saved in must also lie apart (8.31).
  - Tests: `a_media_path_overlapping_an_own_folder_or_another_media_path_is_refused`; `ui/scripts/folder-mark.test.ts`; `a_media_path_folder_missing_or_unreadable_is_refused_and_a_read_only_one_saved` (`crates/bowerbird/src/settings_save.rs`); `a_refused_media_path_says_what_its_path_takes`; `nothing_changes_in_a_media_path_that_now_overlaps_an_own_folder`; `a_typed_folder_is_refused_for_the_overlap_it_would_make`; `a_folder_is_checked_against_the_media_paths_as_edited` (`crates/bowerbird-engine/tests/folder_check.rs`); `folder_list_names_only_the_folders_a_page_at_a_time`, `folder_list_refuses_what_is_no_folder`, `folder_list_says_why_a_folder_cannot_be_listed`, `the_top_leaves_out_the_systems_own_folders`, `bowerbirds_own_folders_are_left_out_wherever_they_are` (`crates/bowerbird-library/src/folder_list.rs`); `ui/scripts/folder-path.test.ts`
- **8.11** Bowerbird never renames or moves what is already in your library, unless you ask with Move to (8.33). Changing a tag, or what a media path takes, moves nothing.

  A new file joins the folder its film or show already has. An upgrade or a removal acts on a file where it is now, even if you moved it.

  A folder Bowerbird creates always carries the year once, as in `Title (Year)`, whatever names you set (5.5). That holds even when the metadata source's name already ends in the year. The folder also carries the film's or show's id when another one with the same name and year is listed before it, or when its name has an id set.

  A file name too long for the disk is cut in its episode names, its title and its episode list, never in its year, quality or extension. A cut list gives its first episodes and how many more, as in `S02E01-E03 +97 more`. A cut name ends in letters of its own, so no two files get the same name. Bowerbird still knows every episode the file holds.
  - Tests: `a_long_title_is_cut_keeping_quality_and_extension`; `a_long_episode_list_names_the_first_ones_and_counts_the_rest`; `episode_names_are_cut_before_the_title`; `two_names_cut_alike_stay_apart_and_one_is_named_the_same_twice`; `a_file_whose_name_leaves_episodes_out_holds_them_all_after_a_scan`; `existing_folders_are_kept_and_new_ones_have_the_year`; `a_name_that_carries_its_year_gets_it_once`; `only_a_later_namesake_gets_an_id_and_it_reads_back`; `an_upgrade_replaces_a_moved_file_where_it_is_now`; `a_removal_deletes_a_moved_file_where_it_is_now`; `a_deleted_file_is_upgraded_as_none_and_a_removal_names_it_files_not_found`; `an_upgrade_of_a_film_moved_away_is_placed_under_its_own_name`; `a_move_on_one_filesystem_renames_the_folder_and_keeps_its_hard_links`
  - Code: `naming::placed_path` (`bowerbird-library/src/naming.rs`); `Engine::find_moved` (`bowerbird-engine/src/engine.rs`)
- **8.12** After the first account is made, setup asks for what Bowerbird needs. It has six steps. A step can be opened once every step before it is done or skipped:
  - Import: a short welcome, then the address and key of Radarr, Sonarr or both. One Connect, before Next, asks both at once, or the one whose address and key are filled in. It saves nothing. Each app shows its own answer under its fields. An app that answers shows what it holds, and which profile each of its quality profiles takes (8.7), which you can change there. It also shows its rules for tags and its names (8.7). One that fails, or does not answer within 30 seconds, says why there, and the other still connects. Next waits until one is connected. A kept app counts as connected until its address or key is typed over or it fails. It also waits while an app has an address without a key, or a key without an address. It brings in their films and shows, with how far each app is beside its name. Two seconds after the last one, Download client opens. Opened again, also after a reload or a restart, it shows each kept address, dots for a kept key, what the app held when it was imported, and the profiles you chose. A check stands under its fields, and its card reads Imported once its films and shows are in. Typing another address asks for its key.
  - Download client: the address and sign-in from Settings > Downloads. After an import, the download client that Radarr and Sonarr use is chosen, with its address and user name filled in. Where the two differ, it is Radarr's. They never give a password or a key, so those are left for you to type. Connect, under the fields, tests the client with them and saves nothing. The client's state shows only beside it: a spinner, a check, or a cross with the reason. An edit clears it. Next waits until the client answers with the address and sign-in in the fields. Until then what is filled in or typed is marked as changed, and the count of changes stands beside Next. Next then saves them and goes on. Skip saves nothing, and asks first when you typed something or Connect worked.
  - Media paths: the table of Settings > Storage (5.35), with the same Add Media path, Edit, Remove and arrows. A folder that cannot be used says why under its path (8.10). After an import, each folder Radarr and Sonarr use is filled in at its own path. The one with most films takes films, and the one with most shows takes shows. When neither app has a folder for a kind, the first media path takes it. The others wait for you to say what they take. Each media path without a download folder (5.1) gets the one Radarr's downloads go to in the download client, for a folder of Radarr's, or Sonarr's, for one of Sonarr's. One both use with two different folders is left empty, for you to pick. Without either app it is the download client's default folder. Bowerbird reads their categories only for this, and never changes them. What is filled in, and each change to it, is saved by Next. Until then a changed media path is marked, and the count of changes stands beside Next. With nothing filled in, each change is saved at once, as in Settings. Next waits until each folder is found and overlaps nothing (8.10), and each media path takes films or shows (5.31) and has a download folder (5.1). The media path says what it still needs. One that was not found is looked for again when you come back to the window. The import from Radarr and Sonarr then goes on with the files.
  - Scan: opening it scans each media path not scanned yet (8.2). One already scanned is not scanned again. With no media path it says so, and only Skip goes on. It shows each media path with its name, its folder and how far its scan is, two to a line where they fit. A running scan shows the files it is done with, of all it found. Two film reels show how far it is, and wind once it has listed every folder. They follow the count four times a second, and never wind back during one scan. A finished one shows how many video files it saw, however deep they lie. Nothing comes in over what already shows while they run. Once no scan runs, the import shows how far it is in the same place. Below stands each folder of Radarr's or Sonarr's that is not seen here (8.7). Next waits until each has a folder here or is left out. It sends the answers, and tries a refused or failed scan and a failed import again. Until each folder is answered, this step reads Folders to confirm while another is open.
  - Scan, once every scan and the import ended: one line says how many films and shows the library holds, or how many files were found when it holds none. It opens to the media paths. A media path that could not be read stays under it, with the reason. When all were read, one line of up to eight posters follows, the films and shows added last, in turn. The media paths stay for two seconds first. Meanwhile the eight are picked, once each time the step opens, and looked up before the rest of the library. The line and the posters then come together. One not ready within ten seconds comes without its poster, or within two when the step opens with all of it ended. Nothing in that row changes after that, however much is looked up. The posters do not say No Tracker, since trackers are set up in the next step, or Looking up. Issues stands below when something waits for you: the list of the Import tab, with the same count (8.8, 8.27). Import takes in what is ticked, ignores the rest and opens the next step. Continue opens it and leaves the issues for the Library's Import tab.
  - Trackers: Next waits until there is a tracker that is on and every tracker shown is connected, with nothing typed since. A line taken off the list, or a pick you cancel, holds nothing. Each tracker of your own must answer. For a Prowlarr, the Prowlarr itself or one tracker from it is enough. When none of its trackers has answered yet, Next asks them in turn, and goes on once one does. One switched off is not asked and holds nothing. What failed has a cross and the reason beside its Connect.

    The step lists each tracker with its Adapter, Connect and a delete button, over the Site part of Settings > Trackers' add page. Connect, under its fields, tests the tracker or the Prowlarr you picked and saves nothing. One that answers joins the list, not saved yet, and the form is free for one more. One that does not stays in the form, to be corrected. After an import, it also lists the Prowlarr that Radarr's and Sonarr's indexers come through, and each other Torznab indexer they use. Each is a whole line: its name, the Adapter it is added with, its address to change, and its key to type. Connect on a line tests it alone and saves nothing. A line found with all it needs, which is one that needs no key, connects by itself, once: as the step opens, or when the line is found later. Such lines connect at the same time. A line you typed in, or that failed, waits for you to press Connect. The line stays in place, so a wrong key can be typed again there. Each line but Prowlarr has a box, No API key, for a site that needs none. Ticking it clears the key and turns its field off. It starts ticked where the indexer has no key there. A line's delete button takes it off the list, and removes the tracker if it was saved.

    What waits for Next is marked as changed. Next saves the whole list at once and goes on. Prowlarr's sites come in with that Next, which waits until they are trackers here. If the Prowlarr cannot be read or has no sites, the step stays and says so, and what was saved stays saved. Skip or a reload loses what is not saved, and both ask first when you typed or added something.
  - Complete: in Shadow, what Active and Shadow each do, with two buttons that both end setup. Switch to Active opens its page (5.13). Continue in Shadow, here and on that page, opens the Library and keeps Shadow on. In Active, one button instead: Finish setup and take me to Library. On the way to the Library, the window turns black over 1 second with the words Setup Complete 🎉. They stand for 2 seconds, or longer until the Library is drawn, and fade out to it. A person who asked for less motion sees no fade.

  Every step but Complete has the same two buttons, but for Scan once it has ended. Next is enabled only when the step can go on as it stands: something is there to confirm, every required field is filled in, nothing is refused, and no Connect in the step is still being answered. In a step that connects something, the last Connect must also have succeeded with the values now in the fields. An edit after it turns Next off until Connect succeeds again. What is missing is marked where it is. Next applies what the step holds. A spinner beside it shows while it works, then a check, and only then the next step opens. When something fails, the step stays and says what. Skip always goes on with only what is saved, as the question mark beside it says. On Media paths with none saved it goes past Scan too, since there is nothing to scan.

  During setup a person can open no other page: any other address leads back to setup. The open step changes only by Next, Skip, Import or Continue on Scan, a click on a step, or a link in a hard error. Back and Forward do not change it: moving between steps adds nothing to the browser's history. A reload opens the same step. The address of a step that cannot be opened yet, such as one kept from an earlier install, opens the first step still to do. What a browser tab keeps from another user or another install is dropped at sign-in. The header shows only the mode, the restart line and Sign out: no menu, no search and no account link. A link to a closed page is plain text. The pages for signing in and for approving an agent's sign-in (9.2) stay open. The API and MCP do not wait for setup. Setup has no step for an agent, because an agent needs a public address. Settings > Sign-in and Tokens has the MCP address and a guide.

  A new install starts in Shadow, so nothing is downloaded before setup ends. Next on Import keeps each Radarr and Sonarr that is connected, in Shadow and in Active. Shadow imports from them by itself (8.15); Active asks them nothing. Skip on Import with none kept turns Shadow off, because there is nothing to compare with, and Complete then says nothing about it. Giving a first Radarr or Sonarr after that turns it on again. Each change of the mode restarts Bowerbird. A mode the environment sets is never changed. An install that was there before this keeps its mode.

  A tracker you add starts a search for everything missing (3.2), so the Scan step comes before it. Once the scans and the import end, Scan says how many films and shows Radarr and Sonarr have files of that are not found here, when there are any. It holds up nothing. `import_get` also gives what is missing under each media path.

  Setup can end without a media path. The last of these steps leads to the first step still to do, or to Complete when none is.

  A step reads Done once its setting is in place:
  - Import, once Radarr or Sonarr is connected, one of them is kept, or an import has their films and shows.
  - Download client, once it answers. One that does not shows its state instead, such as Not answering, and holds up nothing.
  - Media paths, once there is one.
  - Scan, once every media path's last scan succeeded and nothing waits, or you went on with Import or Continue. It has no mark while an import runs, waits for a folder or is still to come.
  - Trackers, once there is one.

  A step without its setting reads Skipped once you skipped it, and also while a later step is open. You passed a step once its Next went on or you pressed Skip. Passing any step passes Import too, and leaves the mode as it is. Opening another step passes nothing, so a step can read Skipped and still be to do. Which steps you passed is kept, also over a restart. A step whose Next saved something has no mark until its setting is read back, and never reads Skipped meanwhile. Once setup was skipped, every other step without its setting reads Skipped too.

  Setup goes on until someone ends it, with the button on Complete or with `onboarding_skip`. That is kept, and setup never closes the other pages again. An install that already has a media path starts no setup. Until a media path exists or setup ended, a missing download client, media path or tracker raises no warning and no hard error. Each appears then, and is never dated earlier. The warning of what is not imported (8.8) waits for the end of setup. A settings file that does not load is a hard error all the same (7.9).

  The download client is qBittorrent, Transmission, Deluge or rTorrent. Each has its own settings, and only the chosen one's are shown and used. What you typed for another one is not saved. A save of the choice applies at once. Bowerbird removes its own downloads in progress or in error from the client used before, with their files (5.1), and queues them again in the new client: the same releases, and none is refused for it. A finished download stays in the client used before, and Bowerbird no longer removes it there. Every other program's stays too. A download in progress that Bowerbird cannot remove stays there too, for example when that client does not answer. The history on Activity says what became of each. The same holds when the client gets another address. If it is the same client there, leave the downloads that stay: Bowerbird goes on with them. When its address is emptied, they wait until a client is set.

  When downloads are in progress in the client used before, a dialog asks before the save. It says how many are lost and removed there, how many stay there for you to remove, how many finished ones are not in the library yet, and that Bowerbird queues them again in the new client. One whose files are being checked stays. In Shadow it says that they are not queued again. Cancel saves nothing.

  The download client's user name, password and API key are each optional, and all three may be saved. Transmission and rTorrent have no API key, and Deluge has only a password. rTorrent's are those of the web server in front of it. Bowerbird uses the API key when there is one, else the user name and password, else no sign-in. It sends a user name without a password, or the reverse, as it is, and the client's answer decides. An API key goes with every call, with no sign-in before it. qBittorrent takes API keys from version 5.2 on. With an older one, Bowerbird says that it needs 5.2. Deluge must have its Label plugin on. With it off, Bowerbird says so and adds nothing. When Deluge's web page is connected to no daemon and lists exactly one, Bowerbird connects it. rTorrent makes no download folder, so a release waits while its folder is missing. It also waits while Deluge has no such folder, which a missing path mapping causes. A client that sees a folder at another path than Bowerbird has a path mapping: Path in Deluge, named after the client, and Path in Bowerbird. A warning then says so. The password and the key are kept as secrets. A save is never refused because the client does not answer. The save tests the client at once. Connect tests the client with what is typed, or with what is saved when nothing is typed, and saves nothing. It signs in each time, so a wrong password fails also while Bowerbird is signed in. A new password you save signs in again at once. A check beside it says Bowerbird reaches the client and signs in, and a cross says why not. This holds on the step and on Settings > Downloads. A user name and password that qBittorrent refused on Connect are not sent again for 15 minutes, because it bans an address after five wrong passwords. Until then Connect gives the same answer.
  - Tests: `the_library_is_scanned_when_onboarding_timed_it`; `the_folder_check_probes_a_folder_and_records_nothing`; `onboarding_is_skipped_once_with_no_media_path`; `onboarding_says_whether_a_tracker_is_set`; `the_download_client_step_saves_a_secret_and_its_test_answers`; `the_chosen_client_is_the_one_asked` (`crates/bowerbird/src/settings_save.rs`); `only_another_client_or_address_is_a_switch` (`crates/bowerbird/src/client_switch.rs`); `an_onboarding_ended_without_a_download_client_leaves_it_off`; `onboarding_goes_on_past_the_media_paths_until_it_is_ended`; `a_step_gone_on_from_stays_passed_and_does_not_end_setup`; `an_install_already_set_up_never_goes_back_to_setup`; `ui/scripts/onboarding.test.ts`; `ui/scripts/kept-for.test.ts`; `ui/scripts/setup-arr.test.ts`; `ui/scripts/scan-progress.test.ts`; `ui/scripts/film-ease.test.ts`; `ui/scripts/setup-cards.test.ts`; `ui/scripts/tracker-confirm.test.ts`; `ui/scripts/import-offers.test.ts`; `ui/scripts/download-client.test.ts`; `a_test_of_a_typed_prowlarr_stores_nothing` (`crates/bowerbird/src/prowlarr.rs`); `a_clients_address_is_put_together_from_its_fields`, `radarrs_client_is_offered_where_the_two_differ`, `another_client_is_offered_with_the_folder_its_downloads_go_to`, `a_prowlarr_is_found_by_its_numbered_addresses`, `no_password_or_key_is_kept_masked_or_not` (`crates/bowerbird-compare/src/import/offered.rs`); `a_user_name_a_password_and_an_api_key_are_each_optional` (`crates/bowerbird/src/settings_save.rs`); `a_key_goes_before_a_user_name_and_password_and_those_before_nothing`, `a_qbittorrent_that_trusts_the_address_needs_no_sign_in`, `an_api_key_goes_with_every_call_and_nothing_signs_in`, `a_client_test_asks_with_the_typed_values_and_stores_nothing`, `a_client_test_asks_the_client_picked_and_leaves_the_saved_one`, `a_wrong_password_fails_while_the_client_is_signed_in`, `a_client_test_sends_no_saved_password_to_a_new_address`, `a_refused_password_tested_again_is_not_sent_again` (`crates/bowerbird/src/client_test.rs`), `a_refused_api_key_is_told_apart_from_a_qbittorrent_too_old_for_one` (`crates/bowerbird-indexers/tests/qbittorrent_flow.rs`); `a_deluge_without_labels_is_down_and_is_given_nothing`, `a_restarted_deluge_is_signed_in_to_and_connected_again` (`crates/bowerbird-indexers/tests/deluge_flow.rs`); `ui/scripts/import-offers.test.ts`; `a_scan_counts_each_video_however_deep_it_lies`; `after_an_import_each_media_path_says_what_they_have_and_what_is_found_and_missing` (`crates/bowerbird/src/import.rs`); `a_client_address_saves_whether_or_not_it_answers_and_its_test_says_which`; `ui/scripts/live-downloads.test.ts`; `setup_turned_to_shadow_keeps_its_mode_and_connection_after_the_restart`; `ui/scripts/compare-connection.test.ts`; `only_a_new_install_starts_in_shadow_and_a_saved_mode_stays`, `an_install_with_anything_of_its_own_keeps_active`; `what_onboarding_has_not_set_up_waits_for_it_to_end`, `no_media_path_waits_for_onboarding_to_end`, `a_skipped_onboarding_wakes_the_worker`; `the_folders_radarr_and_sonarr_use_are_listed_beside_the_default` (`crates/bowerbird/src/save_path_overlap.rs`); `the_folder_of_another_programs_category_is_read` (`crates/bowerbird-indexers/tests/qbittorrent_flow.rs`); `a_clients_category_is_kept_and_does_not_part_it` (`crates/bowerbird-compare/src/import/offered.rs`)
  - Code: `onboarding::unfinished` (`bowerbird-library/src/onboarding.rs`); `library_compared` (`bowerbird-compare/src/import/library_compared.rs`); `Onboarding` (`ui/src/pages/Onboarding.tsx`), `modeAfterImport`, `canGoOn`, `isConnected`, `importGiven`, `trackersConnected`, `pressNext`, `stepAt`, `reachable` (`ui/src/onboarding.ts`); `keepFor` (`ui/src/kept-for.ts`); `trackersFailing` (`ui/src/tracker-confirm.ts`); `ImportOffers` (`bowerbird-compare/src/import/offered.rs`), `offerRows`, `offerSave`, `saveOfAll`, `connectsItself` (`ui/src/import-offers.ts`); `cardsOnce` (`ui/src/setup-cards.ts`); `setup_mode::run` (`bowerbird/src/setup_mode.rs`)
- **8.13** Before you remove a media path, Bowerbird says how many films and shows it holds, counted together. Their files stay on disk and in the library, but are no longer scanned. After that they are under no media path. The Library counts them in Everything and in no media path's tab.

  What waited on the Import tab from that media path leaves it at once, with its counts and its waiting scan. If another media path has a hard link of a file the removed one held, the next scan there records the file at that place.

  A folder added again keeps what it held, even under another name:
  - Its films and episodes keep their own files. None is listed as a second video.
  - A path you ignored stays ignored.
  - A film or show you placed on it stays placed there.
  - Tests: `media_path_list_counts_what_each_media_path_holds`; `a_removed_media_path_keeps_its_titles_and_files_and_is_not_scanned`; `a_removed_media_paths_titles_are_under_no_tab_and_every_count_agrees`; `a_title_is_under_the_media_path_it_belongs_to`; `a_folder_added_again_under_a_new_id_keeps_its_files_and_ignores`; `a_folder_added_again_under_a_new_id_keeps_its_titles_picks`; `a_removed_media_path_leaves_nothing_on_the_import_tab`, `a_removed_media_paths_scan_keeps_no_refusal` (`crates/bowerbird-library/src/library_scan.rs`), `a_file_held_in_a_removed_media_path_is_held_at_its_hard_link` (`crates/bowerbird-library/src/library_scan.rs`); `a_removed_media_path_takes_its_listed_files`, `a_removed_media_paths_scans_are_canceled_or_end_as_done` (`crates/bowerbird-engine/tests/library_changes.rs`)
  - Code: `Engine::forget_removed_media_paths`; `media_path_choice::listed_under` (`crates/bowerbird-library/src/media_path_choice.rs`); `re_added::take_over`, `want::move_picked_media_path`
- **8.14** You can match a film or show that was matched to the wrong one again, with Change match. Its files, profile, request and folder stay. A file the new match does not list is pointed out. Nothing is deleted. A new match is refused while a search or a download for the film or show runs. It is also refused when another film or show in the library already has it.

  Picking a match puts it among the page's changes, and the save applies it (1.40).

  What the old match's searches found is dropped, and the new match is searched at once, as a new request is. Until that search ends, the request shows no last search. The old searches stay in History. Choose searches again.

  Each film in the results shows its listed running time beside the held file's. One more than a tenth off reads Shorter or Longer. Where the source's search lists no running time, Bowerbird looks up the first 8 films, one lookup each. A film whose lookup fails shows no time. No other search makes these lookups.
  - Tests: `a_matched_show_is_matched_again_and_keeps_its_files_and_want`; `a_change_of_match_drops_the_old_searches_and_searches_again`; `a_change_of_match_wakes_the_worker` (`crates/bowerbird-engine/tests/change_of_match.rs`); `ui/scripts/rematch.test.ts`; `a_running_search_looks_up_the_first_8_films_and_a_failed_lookup_leaves_one_out`, `a_search_not_for_matching_a_file_looks_nothing_up` (`crates/bowerbird-metadata/tests/running.rs`)
  - Code: `offersRematch`, `heldRunningSeconds`, `lengthAgainst` (`ui/src/rematch.ts`); `want::rematch`, `want::missed`; `ListOf::is` (`pick.rs`); `fold` (`job.rs`); `metadata_search`'s `running`, `MetadataSearch::with_running` (`bowerbird-metadata/src/operations.rs`)
- **8.15** In Shadow, Bowerbird reads the history of the stored Radarr and Sonarr at start and then every 15 minutes. It keeps what each grabbed, imported, failed and deleted for an upgrade, each record once. The first read of a source starts 30 days back. After that, each read goes on from the newest record, also after a restart or a new version. In Active, Bowerbird asks them nothing.

  Each poll also imports the films and shows added there since the last import. A full import (8.7) runs every hour, and as soon as a source first answers. So a film or show they start to monitor is requested here. What you decided here stays (8.7).

  At start, a read that gets no answer or an error is tried again four times, from 5 to 40 seconds apart. A read that fails raises one warning for that source. The warning says why: no answer, a refused key, or an answer Bowerbird cannot read. It names no address and no key. The next read that works closes it.
  - Tests: `a_first_poll_keeps_every_record_once_and_a_second_keeps_no_duplicate`; `a_restart_mid_read_goes_on_from_where_each_source_was`; `the_hourly_import_gives_a_new_film_its_want_and_keeps_a_persons_changes`; `an_import_keeps_a_persons_locked`; `a_source_that_answers_late_is_imported_at_once`; `a_refused_key_warns_once_and_the_next_poll_that_works_logs_nothing`; `a_failed_read_at_start_is_a_warning_and_the_poller_reads_every_poll_after`; `an_answer_none_of_whose_records_reads_is_a_warning`; `a_source_that_answers_a_moment_after_a_start_raises_no_warning`; `a_source_that_never_answers_after_a_start_is_one_warning_after_the_tries` (`crates/bowerbird-compare/tests/hourly.rs`); `the_compare_poller_runs_only_in_shadow`; `every_kept_compare_record_decodes`; `a_source_with_no_last_read_is_read_back_and_a_kept_record_gains_its_size`; `a_film_added_and_grabbed_there_reads_both_choices_after_one_poll` (`crates/bowerbird-compare/tests/searches.rs`)
  - Code: `READ_BACK` (`bowerbird-compare/src/poller.rs`); `compare_record::read_to`, `compare_record::keep`; `Importer::run_added` (`bowerbird-compare/src/import/operations.rs`); `Listed::added_since` (`bowerbird-compare/src/import/arr.rs`)
- **8.17** A film or show can be in the library twice: once from a folder on disk and once from a request. When a lookup of either one shows they are the same, they become one. The files join the request where they lie.

  They stay two when joining could lose something:
  - Both hold a file for the same film or episode, or one is downloading an episode the other holds.
  - The one from disk holds two files for one episode of the other.
  - The one from disk has a request, a download or a warning. A finished download counts until it is cleared.
  - You made a choice on the one from disk: a profile, Locked or a media path. Removing it counts too.
  - The two have other ids that differ.

  A file named by air date or by absolute number is the same episode as one named by season and number.

  Two that stay apart get one warning, which names both and says why with a fixed reason such as `both_hold` or `has_want`. A warning an older version stored reads `kept_apart`. Later lookups raise no second one, and the warning itself does not keep them apart. It closes when a lookup joins the two, or when you remove either one.

  When a lookup of the one from disk keeps them two, that one stays unmatched. Its last match reads Match refused, and its request reads Not merged until the warning closes. The refusal gives the other's name and year. A search you picked it from keeps what you typed. When a refresh of the requested one keeps them two, the one from disk keeps the id.

  Each episode that joins follows the request's choice of seasons. An episode outside that choice is not upgraded, and its file stays. An episode whose file is gone is not requested, and neither is one the source does not list.
  - Tests: `a_refresh_merges_the_title_that_holds_the_id`; `a_refresh_leaves_the_id_off_when_both_hold_an_episode_until_the_holder_is_removed`; `not_merged_does_not_stop_the_merge_that_closes_it`; `an_adopted_title_whose_match_names_a_held_one_joins_it`; `an_adopted_title_stays_apart_when_both_hold_the_same_episode`; `an_adopted_title_a_person_chose_for_stays_apart_until_the_choice_is_undone`; `an_adopted_title_stays_apart_from_a_removed_one`; `a_joined_episode_reads_by_the_wants_scope_and_keeps_its_file`; `a_moved_episode_the_want_takes_is_missing_and_an_unlisted_one_stays_skipped`; `a_moved_episode_whose_file_a_person_let_go_stays_skipped`; `an_episode_both_titles_hold_or_one_holds_twice_keeps_them_apart` (`crates/bowerbird-engine/tests/held_ids.rs`); `a_recorded_miss_joins_the_film_held_without_a_file` and `a_recorded_miss_of_a_film_held_with_its_own_file_stays_apart_under_one_not_merged` (`crates/bowerbird-engine/tests/adopted.rs`); `a_title_kept_apart_from_the_wanted_one_reads_refused_and_not_merged` (`crates/bowerbird-engine/tests/no_match.rs`)
  - Code: `want::merge_holders`; `want::match_adopted`; `want::kept_apart_by`; `want::already_this`; `AttemptPick` (`ui/src/unmatched.tsx`); `warning::not_merged`, `warning::close_not_merged_of`; `want::settle_moved`
- **8.20** What an import does with something Radarr or Sonarr does not monitor depends on its files:
  - A film with a file comes in Locked (2.10), with the profile of its quality profile (8.7). One with no file is left out.
  - A show they monitor nothing of comes in the same way when it has a file. With no file it is left out.
  - A show they monitor in part does not come in Locked. The seasons they monitor whole come in ticked, and the others not ticked (1.3).

  Nothing else sets Locked at an import. A film or show they monitor under a quality profile with upgrades off comes in unlocked and is upgraded like any other.

  An import never sets one Locked because it could not see its files.

  An import never changes Locked on a film or show that has a profile. It stays on or off, whether you set it or an earlier import did.
  - Tests: `an_import_brings_in_what_they_hold_and_changes_nothing_else` (`crates/bowerbird/src/import.rs`); `an_import_changes_no_locked_beside_a_profile`; `a_persons_off_stands_for_an_unmonitored_held_film`; `a_held_show_is_locked_only_when_the_source_monitors_nothing_of_it`; `each_skip_says_why`; `an_import_that_finds_no_file_does_not_set_a_monitored_film_never_to_upgrade`
  - Code: `import_item` (`bowerbird_compare::import`)
- **8.27** The Library's Import tab has one list, and the tab's number is how many rows it has. In this order, it holds:
  - What no film or show has yet and has a match (8.8).
  - The same with several matches or none.
  - What cannot be imported as it lies, such as a folder with no video or a Duplicate file (8.48). Each says its reason in place of a match, and has no box to tick.

  Under the list stand the films and shows in the library that have no match, or whose name fits several. They have their own counts, which the tab's number leaves out. The tab shows only while the list or these have something. The page's address keeps the name filter, so a reload shows the same.

  You can say which film or show a video is, and for a show its season and episode. Dismiss, on every row, ignores its file or folder. The row leaves the list and the count, and no scan lists it again.

  No page lists what is ignored. An agent can, and can take an ignore back. The file is then listed again at once, as the last scan found it. If that scan passed the file over because it was ignored, the file keeps the reason of the scan before. With no reason before, a film or a whole show is listed to import, and an episode ignored by itself reads Unscanned. The next scan takes it in or lists it.

  The kept files of a removed film or show are among what cannot be imported, with the reason Title removed. Each links to the film or show it was kept from. The next scan lists them, whether they stayed in the library or came back later. Requesting the film or show again takes them off the list.

  A film or show with no match says No match on its card in the Library, where other cards show their state. It still counts in Everything and in its media path's tab, and again under Import.

  When you pick a match for a film, in the library or not yet imported, each entry shows its listed running time beside the file's, with Shorter or Longer as in 8.14.
  - Tests: `a_held_film_with_a_want_and_no_match_is_listed_as_no_match` (`crates/bowerbird-engine/tests/adopted.rs`); `library_unmatched_counts_agree_with_what_each_filter_lists`; `library_unmatched_filters_and_pages`; `an_unimported_films_running_time_is_read_only_when_asked`; `a_removed_title_stays_removed`; `a_removed_films_kept_file_is_listed_taken_back_and_ignored` (`crates/bowerbird-engine/tests/kept_files.rs`); `what_a_person_settles_stays_settled`; `a_person_picks_the_show_and_episode_a_file_holds`; `an_ignore_is_listed_repeated_without_a_change_and_taken_back`; `an_ignore_taken_back_lists_what_the_last_scan_found_at_once`; `an_ignore_taken_back_lists_what_a_scan_would_adopt_at_once`
  - Waits on #14: a local run, by hand
  - Code: `Unmatchable::waits`; `unmatched_page` (`bowerbird-library/src/library_scan.rs`); `of_removed`, `Adoption::known_at`, `adopt_kept` (`bowerbird-library/src/media_file.rs`); `media_file::removed_title_at`; `ImportScreen` (`ui/src/import-screen.tsx`); `useUnmatched`, `TitlesToMatch`, `useNoMatch`, `useHeldSeconds`, `MetadataSearch` (`ui/src/unmatched.tsx`); `ImportMatchDialog` (`ui/src/import-match-dialog.tsx`); `LibraryUnmatched::read_running`; `TitleCard` (`ui/src/title-card.tsx`)
- **8.29** The top of the Library says what the last scan really did. A media path that is not loaded (8.4) reads Media path not loaded until a scan finds it loaded. One whose scan was refused for another cause, an overlap or a failure, reads Scan refused until a scan of it succeeds. Dismissing its warning does not hide either. Its own tab says why and when the last good scan was, and gives the path of one that is not loaded. The tab of any other media path shows the free space on its disk. Everything and Import name the media path.

  Everything shows the oldest scan among the media paths, so it never reads just now over one that was left alone. The size, and the file count in `media_path_list`, leave out files that a refused scan did not find. A page opened during a scan shows that the scan is running.
  - Tests: `a_refusal_lists_past_its_dismissed_warning_and_counts_only_files_found`, `media_path_list_says_a_media_path_is_scanning_until_its_scan_ends` (`crates/bowerbird-library/src/library_scan.rs`)
  - Code: `live_files_by_media_path` (`crates/bowerbird-library/src/media_file.rs`); `ScanHead` (`ui/src/scan.tsx`)
- **8.31** Each folder the download client saves downloads in and each media path must lie apart. Such a folder is a media path's download folder (5.1). Neither may lie inside the other, because removing a download could then remove a library file.

  Saving a media path or a download folder that breaks this is refused. The refusal stands under the field you changed. It says how the two folders overlap and to give downloads a folder of their own. It names only the folder you did not change. The folder check says the same before you save and in setup (8.10).

  Bowerbird compares the folders as the disk finds them, through symlinks and mappings.

  The dialog that adds or edits a media path marks its download folder the same way (8.10). The folder is required (5.1), and a new media path starts with the download client's default folder when a download client is set. Save waits until the folder is found and overlaps no media path. A save through an agent is refused for the same reasons, and for a folder no path mapping gives the download client.

  The two can also come to overlap without a save, as when a folder becomes a link. Bowerbird still starts. Each media path concerned then raises one warning that names both paths. It closes when a start, a save or a scan finds the two apart.

  A download that was still saved inside a media path is not placed, and its file is not deleted. Its job fails and says to give downloads their own folder.
  - Tests: `a_download_inside_the_library_out_of_sight_or_shared_keeps_its_files` (`crates/bowerbird-engine/tests/file_safety.rs`); `a_media_path_overlapping_a_download_folder_is_refused_under_its_path`, `a_download_folder_overlapping_a_media_path_is_refused_and_warned_of`, `an_overlap_in_the_files_warns_once_and_a_fix_closes_it` (`crates/bowerbird/src/save_path_overlap.rs`); `a_save_path_reached_through_a_symlink_or_not_made_yet_is_held`; `a_media_path_saves_only_with_a_download_folder` (`crates/bowerbird/src/save_path_overlap.rs`)
  - Code: `Engine::inside_library` (`crates/bowerbird-engine/src/engine.rs`); `save_path_overlaps` (`crates/bowerbird-library/src/own_folders.rs`); `joint_check`, `download_folder_refusals`, `SavePathOverlap` (`crates/bowerbird/src/save_path_overlap.rs`); `warning::save_path_overlaps`
- **8.32** A library with media paths needs one that takes films and one that takes shows. One media path may take both, and the only one does. A save that leaves a kind with none is refused and names it.

  The last media path of a kind (5.31) takes that kind in a scan too. A film or show that goes to a read-only one is refused, as with any read-only media path (5.6).

  Remove on a media path that alone takes films, or shows, says that no other does, and offers only Cancel. With two media paths, the one left takes both. When the save would refuse a removal for another reason, Remove says that reason and offers only Cancel.

  A library saved before this was needed still loads. Until some media path takes a kind, a film or show of that kind is refused.
  - Tests: `media_paths_save_only_while_films_and_shows_are_both_taken`; `a_media_path_says_what_a_save_removing_it_refuses`; `a_media_path_remove_says_every_refusal_of_the_librarys_save`; `a_library_that_takes_no_shows_loads_with_a_hard_error_naming_them`; `a_film_in_the_films_default_whose_rules_take_only_shows_is_adopted`; `a_want_for_a_read_only_default_is_refused_with_its_name`; `title_create_is_refused_while_no_media_path_takes_the_title`; `once_a_media_path_takes_films_a_waiting_film_is_searched_and_its_warning_closes`
  - Code: `library_on_save`, `media_path_choice::choose` (`bowerbird-library`); `Config::replace_refused` (`bowerbird-settings/src/config/items.rs`); `media_path_remove_refused_of` (`bowerbird/src/main.rs`); `Library::default_for`, `Library::missing_defaults` (`bowerbird-core/src/library.rs`); `RemovePath` (`ui/src/pages/SettingsBlocks.tsx`)
- **8.33** Move to moves a film's or show's folder to another media path, only when you ask. On its page you choose the media path in a dialog, and the save moves it (1.40). The Organizer can mark many moves at once (8.40).

  The dialog shows the old and new place, how many files move and their size. For a copy it also shows the space needed and the space free. An agent's plan lists each file, whether it is renamed or copied, and whether a seeding download shares it. It also names the old folder the move deletes and the media path a new file would go to if none were picked (5.31). A move does only what its plan showed. If the files changed since, nothing moves and you are told.

  A film or show with no file moves nothing, in Shadow too. The next file goes to the media path you choose. This is refused only when that media path is not loaded (8.4), is read-only or takes only the other kind, or while a download is being placed. The Organizer and its Tasks move only what is on disk.

  A move queues one Task per file (8.39):
  - On the same filesystem a file is renamed in one step that never replaces anything. Hard links to seeding downloads stay.
  - To another filesystem a file is copied and checked byte for byte. Only then is the old file deleted. A copy that fails or differs deletes nothing old and removes its own copy.
  - A file's Task fails when its new place holds another file, or when the file changed since it was queued. That file stays whole in its old place, and the other files still move. The folders made for it in the new place are removed if they are empty. A folder that was there before stays.
  - A copy that writes nothing for 10 minutes fails in the same way.
  - On a disk that cannot rename a file without the risk of replacing another, such as exFAT on macOS, each file's Task fails in the same way. The Task and the check of a media path's folder say it in the same words. The dialog that adds or edits a media path shows it as an amber mark after the folder, and Save works all the same. In Shadow the folder is not checked for it.

  The old folder is removed once it is empty.

  Moving files is refused when:
  - Bowerbird runs in Shadow.
  - A download of the film or show is being placed, or a move of it is already queued.
  - Either media path is not loaded (8.4) or is read-only.
  - The new place already has a folder of that name that this move did not fill.
  - The folder is a symlink, or it holds another film's or show's file.
  - One of its files lies outside its folder, or its files lie in two folders.
  - The media path takes only the other kind. One that takes both kinds, or neither, takes either.
  - The copies do not fit. The refusal gives the space needed and the space free. It counts copies still waiting and those earlier in the same list. Copies within one ZFS pool are not added up, because each old file is deleted before the next copy starts.

  While files move, the film or show is listed under its old media path until the last of its own files has moved. Later scans and new files then use the new place.

  A restart in the middle of a file leaves it whole in its old or new place, and its Task then runs again or is done. A move queued before a restart in Shadow moves nothing, and its Tasks fail.
  - Tests: every test in `crates/bowerbird-engine/tests/moving.rs`; `a_save_that_leaves_no_file_still_changes_the_media_path` (`crates/bowerbird-engine/tests/title_update.rs`); `a_start_after_the_rename_records_the_move_and_finishes_it`, `a_start_that_finds_a_strangers_file_ends_the_move_failed`, `a_start_after_a_copy_was_renamed_into_place_deletes_the_old_file` (`crates/bowerbird-engine/src/moving.rs`); `a_restart_during_the_third_files_copy_leaves_it_whole_and_the_queue_finishes`, `a_file_that_cannot_move_stays_whole_and_the_move_queued_again_lands_the_title`, `a_titles_recorded_file_moves_last_so_it_is_listed_where_it_was_until_then`, `a_move_queued_before_a_restart_in_shadow_moves_nothing` (`crates/bowerbird-engine/tests/tasks.rs`); `a_move_whose_copy_moves_no_byte_for_10_minutes_fails_and_then_the_next_runs` (`crates/bowerbird-engine/tests/tasks.rs`); `copies_past_the_room_are_refused_in_one_list_and_beside_the_queued_ones`; `copies_within_one_pool_are_not_summed`; `a_running_copy_takes_only_the_room_it_has_left`; `a_disk_without_a_noreplace_rename_moves_nothing`, `a_failed_move_removes_only_the_folders_it_made` (`crates/bowerbird-library/src/guard.rs`); `a_probe_says_a_disk_cannot_move_files_only_without_a_noreplace_rename` (`crates/bowerbird-files/src/placer/placement.rs`); `ui/scripts/folder-mark.test.ts`
  - Code: `Engine::move_title`, `move_tasks`, `Engine::move_file` (`crates/bowerbird-engine/src/moving.rs`); `guard::move_file`, `guard::clear_copied`, `guard::remove_emptied_folder` (`crates/bowerbird-library/src/guard.rs`); `media_file::move_file`; `NEWEST_FILE_MEDIA_PATH` (`crates/bowerbird-wants/src/want.rs`)
- **8.36** Bowerbird reads a file's HDR and tracks from its headers, in Matroska, MP4, AVI and MPEG-TS. It reads them when it places a download and when a scan reads the file (8.1). A fact the headers do not state is not known.

  A file's HDR is HDR10, HDR10+, HLG, Dolby Vision with the base under it, or none. Bowerbird looks in this order:
  - The container. Matroska and MP4 state HDR there. MPEG-TS states Dolby Vision in its program map.
  - The video stream's sequence header, when the container states no transfer. The transfer says how brightness is stored.
  - The first frame of an HEVC, H.264 or AV1 stream. In MPEG-TS, every frame at the start of the file is read.

  The first frame can add to what the others state:
  - An alternative transfer of HLG or PQ wins over a stated transfer, because an HLG stream states BT.2020 for sets without HLG.
  - HDR10+ metadata makes the picture HDR10+, unless a stated transfer is not PQ. Under Dolby Vision, the file reads Dolby Vision + HDR10+.
  - Dolby Vision data (an RPU) proves Dolby Vision when nothing else states it.

  The headers prove that a file has no HDR when:
  - They state a transfer that is not HDR.
  - The stream has 8 bits per sample and states no transfer. HDR needs 10 or more. MPEG-1, MPEG-2, MPEG-4 part 2, VC-1 and VP9 profiles 0 and 1 are always 8 bits.
  - The stream has 10 bits or more, all three places were read, and none states a transfer, Dolby Vision or HDR10+. A player shows such a stream as SDR. An HDR word in the file's name still wins here.

  Where the headers prove nothing, the HDR word in the file's name stands. Where the first frame shows no HDR10+, HDR10+ in the name stays on an HDR10 picture. Where it shows no Dolby Vision, Dolby Vision in the name stays on an HDR picture that has no Dolby Vision record.

  With neither, a file's HDR is not known. Its page and `title_read` leave it blank and never say SDR. This holds for a file placed without a read of its headers, such as a disc image, unless its name reads HDR from its source (2.1). A later scan that reads the headers uses what they state instead of the release's HDR.

  A file Bowerbird places carries its HDR in its name, as in `[WEBDL-2160p][DV HDR10]`.

  Bowerbird records every track the headers state:
  - Video: codec, bit depth and frame rate. A frame rate is stated only when it is constant.
  - Audio: codec, channels, language, Atmos, whether it is the default, and its name.
  - Subtitles: format, language, whether they are forced or the default, and their name.

  Tracks never come from the file's name. A Matroska track with no language is English, as its format says. A language of `und` is not known. An audio track's first frame is read in every container, and wins over the container. It gives the channels, Atmos for E-AC-3 and TrueHD, and the exact kind of DTS. A frame cut short states no Atmos.

  A track's name can say what its container does not flag. The whole word Forced means forced, SDH or "hearing impaired" means hearing impaired, and Commentary means commentary. Only Matroska flags the last two. AVI states no language or flags. A transport stream states no flags or names. A Blu-ray stream with no language in its program map has none.

  On a show's page, the details mark of an episode lists one line per video and audio track, with languages by name. Subtitles take one line per format, with each language once. A track's name is left out when its language and kind already say it. A film's page has one line each for video, audio and subtitles. Its audio line names every track. Its subtitles line counts the tracks in each language, and those for the hard of hearing. A line with more than seven subtitle languages names six and says how many more. `title_read` serves the tracks as `tracks`.

  When every audio track states a language Bowerbird names, the held file is judged by those languages, not by its name's.

  A track's codec has the same words as a release's, so HEVC is `h265` in both. XviD and DivX are told apart. A release name's DTS-HD stays DTS-HD with its kind not known, because only headers tell MA and HRA apart.
  - Tests: `a_matroska_file_reads_back_two_audio_and_two_subtitle_tracks`, `an_mp4_file_reads_back_two_audio_and_two_subtitle_tracks`, `an_avi_file_reads_back_two_audio_and_two_subtitle_tracks`, `a_transport_stream_reads_back_two_audio_and_two_subtitle_tracks`, `a_track_whose_headers_state_no_language_reads_not_known`, `a_matroska_track_without_a_language_element_is_english`, `thousands_of_tracks_keep_64_and_cut_headers_end_in_a_value` (`crates/bowerbird-files/src/process/tracks_tests.rs`); `an_imported_film_serves_its_tracks_through_title_read`, `a_record_written_before_tracks_reads_and_gains_them_at_the_next_scan` (`crates/bowerbird-engine/tests/held_tracks.rs`); `a_held_film_whose_audio_tracks_state_a_dub_is_judged_by_them_in_every_reader` (`crates/bowerbird-engine/tests/held_side.rs`); `ui/scripts/words.test.ts`; `a_track_and_a_release_naming_the_same_codec_are_equal` (`crates/bowerbird-engine/tests/one_codec.rs`), `a_stored_quality_from_before_reads` (`crates/bowerbird-core/src/parsed_release.rs`), `every_codec_and_audio_has_a_word` (`crates/bowerbird-core/src/words.rs`); `a_blu_ray_transport_stream_reads_channels_from_each_audio_tracks_first_frame`, `an_h264_transport_stream_reads_its_frame_rate_from_its_sequence_header`, `a_matroska_dts_track_reads_its_kind_from_its_first_frame`, `a_matroska_truehd_and_eac3_track_read_atmos_from_their_first_frame`, `an_mp4_dts_and_truehd_track_read_their_first_sample`, `subtitle_and_audio_kinds_come_from_flags_else_from_the_whole_word_in_the_name` (`crates/bowerbird-files/src/process/tracks_tests.rs`), `a_scanned_remux_serves_its_tracks_by_their_first_frames_and_names` (`crates/bowerbird-engine/tests/held_tracks.rs`); `an_eac3_seven_one_track_reads_eight_channels_and_atmos_from_either_substream` (`crates/bowerbird-files/src/process/tracks_tests.rs`); `a_scan_takes_an_episodes_hdr_from_its_headers_and_first_frame_else_from_its_name`; `a_placed_dolby_vision_release_keeps_dolby_vision_in_its_name_and_record`; `headers_that_state_a_color_prove_hdr_and_silent_ones_leave_the_name`; `hdr10_hlg_dolby_vision_and_sdr_files_read_as_such_from_their_headers`; `a_placed_hdr_file_keeps_its_hdr_word_and_reads_back`; `a_held_file_with_unread_headers_and_no_hdr_in_its_name_reads_not_known`; `a_placed_file_read_again_keeps_its_releases_hdr`; `an_mkv_with_no_colour_element_and_a_pq_stream_reads_hdr10`; `an_mp4_with_no_colr_box_and_a_pq_stream_reads_hdr10`; `an_mpeg_ts_with_a_pq_stream_reads_hdr10`; `an_mpeg_ts_with_the_dolby_vision_descriptor_reads_dolby_vision`; `a_stream_stating_bt709_reads_not_hdr`; `eight_bits_with_nothing_stated_reads_not_hdr`; `ten_bits_with_nothing_stated_in_a_read_first_frame_reads_not_hdr`; `a_container_fact_wins_over_the_streams`; `reads_the_color_an_hevc_sequence_header_states`; `reads_the_color_of_h264_and_av1_records`; `a_stream_stating_transfer_14_with_an_hlg_alternative_transfer_reads_hlg`; `an_mp4_with_dolby_vision_only_in_its_first_frame_reads_dolby_vision`; `a_first_frame_with_hdr10_plus_metadata_reads_hdr10_plus`; `reads_each_signal_of_a_frames_units`; `a_placed_disc_stream_takes_its_headers_hdr_at_the_first_scan_that_reads_them`
  - Code: `Tracks` (`crates/bowerbird-core/src/plugin/container_reader.rs`); `language::heard` (`crates/bowerbird-core/src/language.rs`); `media_file::fill_read`; `held_file` (`crates/bowerbird-engine/src/engine.rs`); `trackLines` (`ui/src/words.ts`); `audio_frame::read` (`crates/bowerbird-files/src/process/audio_frame.rs`); `kinds_from_names` (`crates/bowerbird-files/src/process/tracks.rs`)
- **8.38** The warning on a wrong file that counts as missing (8.1) offers Want it again, and so does the page beside the file. So does the warning on a file gone from disk (8.4).

  Want it again requests the film, or the whole season of the episode. It does not turn on New episodes. In a Locked show, only the missing or broken episode is downloaded. It uses the film's or show's own profile, or your default profile (2.7) when it has none. For a file gone from disk with no profile, the warning asks which profile to use, and your default is already selected.

  It searches at once. On the page of a film whose file is gone, it waits for your save instead (1.40). The wrong file is replaced only once the new one is in place.

  While a request already searches for the file, the warning shows that request instead. Canceling the request leaves the warning open while the file stays, and Want it again is offered again at once.

  A film or show no metadata service matched has no Want it again. With no id there is nothing to search for.
  - Tests: `a_broken_file_on_a_title_with_no_match_offers_no_want_it_again` (`crates/bowerbird-engine/tests/fetched_again.rs`); `a_gone_file_on_a_title_with_no_match_offers_no_want_it_again` (`crates/bowerbird-engine/tests/gone_files.rs`); `one_broken_episode_of_a_locked_show_is_fetched_again_alone`; `a_canceled_want_leaves_the_broken_files_warning_until_fetched_gone_or_whole`; `an_imported_film_that_never_finished_is_fetched_again_under_its_profile_or_the_askers`
  - Code: `want::unmatched` (`bowerbird-wants/src/want.rs`); `warning::get`
- **8.39** A list of changes to films and shows is queued as Tasks, such as new profiles, Locked on or off, moves and removals. 8.43 lists every kind. Each change is checked first as its own action would check it. One that is refused says why and is not queued. A move or a removal does only what its check showed.

  Tasks run in the background, up to four at once, in this order:
  - First, Tasks that start no search of their own, such as moves and removals.
  - Then, Tasks that search: new profiles, Locked changes and Replace.
  - Last, bulk work. That includes the searches for what is missing after a tracker is added or a gap (3.2). They start a minute apart, and each Task says when.

  Within each group, Tasks start in the order queued. These limits hold too:
  - Two Tasks of one film or show never run at once.
  - Tasks that move or delete files run one at a time, and never beside a scan. One that waits goes before the scans that have not started.
  - Up to eight scans, each of another media path, run at once. They take none of the four places.
  - Tasks that search or look up take at most three of the four places, so one is always free for a move, a removal or a lock. A new profile or Locked change planned with no search does not count as one that searches.
  - A file has at most one queued or running Task. A second move of it adds none.

  Run now, on a queued Task, puts it before all others, whatever the time it was put off to. It starts as soon as the limits above let it, and after an earlier Task of the same film or show that could start too. A film or show locked or removed since its search was put off is still not searched. The trackers' limits hold (3.38): a Task that waits for them cannot be run now, and one run now that meets them waits as any search does.

  A queued Task can be canceled, alone or with all the others. A running one cannot. Each one that runs ends Done or Failed, and a failed one keeps why.

  A Task runs until its own work ends or quits (8.43). While it works, it stores a sign of life once a minute, and the list shows when. A running Task with no sign of life for 30 minutes has failed, and its place is free. Its work may still go on beside the next Task.

  The Task of a new profile or an unlock ends only once no search of its film or show runs, one that already ran included. While it waits, it reads Searching. Each search waits only at its own trackers (3.37).

  The queue is stored. After a restart, the Tasks left run, and none that ended runs again. A Task the restart cut short runs again. A new profile then starts no second search, but waits for the first.

  While a Task runs, every page shows a slim bar under the top menu. It shows one running Task, the first queued, and names what it works on. Once a scan has listed its folders, the bar fills with the files it has read, and their count stands beside it. For any other Task the whole bar is lit. A click opens a list of the running Tasks and those just ended over the page. A queued Task is in neither, whether it waits for its turn, its trackers or a later time (5.13, 3.2). While none runs there is no bar. While some are put off to a later time, the list has an ended Task only if it ended after the oldest one now running or due could start. In Shadow, where the top menu has no Activity, Compare links to it while the list holds a Task. It moves nothing on the page as it comes and goes.

  Tasks in Activity lists every Task at any time but the background ones (8.43), in three parts: In progress, Waiting and Ended. A part with no Task is not there. Waiting has the queued Tasks, first to start first, grouped by the day they start. One that could start now is under Today and reads Queued. A look-up that waits for its next try also says what the last one came to. Each row has Run now, which reads Run next on a Task that could start already, and a Cancel that names what it cancels, such as Cancel look-up. Run now is off once it was pressed, and while the Task waits for its trackers. Waiting says how many films and shows its Tasks are of and when the last one starts. Its Cancel all asks first and names what it cancels.

  In Shadow, each Task does what its own action does in Shadow. Tasks of a run that ended more than 30 days ago are deleted.
  - Tests: `a_list_of_mixed_changes_runs_in_order_and_each_ends_done_or_failed`, `a_restart_during_the_third_files_copy_leaves_it_whole_and_the_queue_finishes`, `a_queued_task_canceled_never_runs_and_its_run_is_deleted_after_30_days`, `the_task_list_pages_past_500` (`crates/bowerbird-engine/tests/tasks.rs`); `a_long_run_of_tasks_takes_each_next_task_without_reading_the_whole_run`, `only_running_and_just_ended_tasks_are_in_progress`, `a_task_run_now_starts_before_the_rest_within_the_limits`, `canceling_all_takes_every_queued_task_and_no_running_one`, `the_waiting_tasks_are_listed_first_to_start_first` (`crates/bowerbird-engine/src/task.rs`); `a_queued_upgrade_run_now_waits_only_for_its_tracker` (`crates/bowerbird-engine/tests/shadow_leave.rs`); `ui/scripts/task-days.test.ts`; `ui/scripts/task-strip.test.ts`; `a_kind_made_for_the_test_is_planned_run_and_listed_through_its_handler`, `the_alive_mark_is_stored_once_a_minute_while_a_handler_works`, `the_queue_starts_no_second_task_of_a_title_while_a_handler_works_however_long`, `a_task_stored_before_the_alive_mark_reads_and_runs` (`crates/bowerbird-engine/src/task.rs`), `task_add_takes_no_unknown_kind_and_no_second_move_of_a_waiting_file` (`crates/bowerbird-engine/tests/tasks.rs`); `a_profile_change_over_many_titles_searches_each_within_the_rate_limit`, `a_restart_mid_search_runs_the_task_again_and_loses_no_search`, `a_move_asked_behind_20_profile_changes_waits_only_for_the_search_running`, `the_plan_counts_the_search_apply_starts_for_a_held_film` (`crates/bowerbird-engine/tests/profile_searches.rs`); `the_plan_and_the_queue_refuse_what_title_set_profile_refuses_in_its_words` (`crates/bowerbird-engine/tests/profile_searches.rs`); `unlocking_3_titles_through_the_queue_ends_with_the_3_searches_planned` (`crates/bowerbird-engine/tests/profile_searches.rs`); `with_tinker_comet_waiting_on_a_paced_tracker_the_tasks_behind_it_finish` (`crates/bowerbird-engine/tests/profile_searches.rs`), `at_most_four_tasks_run_at_once`, `two_tasks_on_files_never_run_together`, `two_tasks_for_one_title_run_in_the_order_queued`, `a_restart_resumes_every_running_task`, `a_task_silent_for_30_minutes_fails_and_frees_its_place`, `three_searches_running_take_a_task_planned_with_none_past_20000_that_search` (`crates/bowerbird-engine/src/task.rs`)
  - Code: `Engine::add_tasks`, `Engine::run_tasks`, `Engine::requeue_cut_short_tasks`, `Engine::cancel_task`, `Engine::cancel_queued_tasks`, `Engine::run_task_now`, `Engine::prune_tasks` (`crates/bowerbird-engine/src/task.rs`); `TaskHandler`, `HANDLERS`, `TitleSetProfile`, `TitleSetLocked` (`crates/bowerbird-engine/src/task_handlers.rs`); `Engine::profile_searches`, `Engine::locked_searches`, `asks_held`, `job::searching` (`crates/bowerbird-engine/src/engine.rs`, `job.rs`); `next_queued`, `waits_behind`, `take_next`, `Busy`, `PLACES` (`crates/bowerbird-engine/src/task.rs`); `TaskHandler::files` (`crates/bowerbird-engine/src/task_handlers.rs`); `unless_stalled` (`crates/bowerbird-engine/src/moving.rs`); `task_counts`, `task_title_counts` (`crates/bowerbird-engine/tables.sql`); `TaskBar`, `Tasks` (`ui/src/task-bar.tsx`); `byDay` (`ui/src/task-days.ts`); `stripOf` (`ui/src/task-strip.ts`)
- **8.40** Organize on the Library page opens Organize Library, where you change many films and shows at once. It shows the Library's films and shows as one table, one row each. The Library's own filters, search text, tabs and sort choose the rows. Back to Library shows the cards again, with the same filters. A reload keeps the view.

  The columns are, in this order:
  - Kind: a television for a show and a clapperboard for a film.
  - Title, with the year.
  - Profile: one column per profile, in the Tuner's order. A dot shows the row's profile now.
  - Media path: one column per media path, with a dot in the same way.
  - Locked: a tick.
  - Res: what the held file shows, such as `1080p`, or `2160p HDR` for any HDR format. Hovering it names the format.
  - Target: its level's target, as a size for its running time.
  - Your files: their size and the distance from that target, such as `21.1GB +41%`.
  - Remove. It reads Delete while `storage.delete_files_of_removed_titles` is on.

  In a narrow window the Profile and Media path circles stand closer together, then a long name is cut. When the columns still do not fit, the whole list scrolls sideways. Kind and Title stay in place.

  A click on another profile, another media path, Locked or Remove marks the row. A second click clears the mark. A mark changes nothing until Apply. It is orange, like every change not yet applied, and the row's profile or media path now stays visible as a ring.

  You can mark many rows at once:
  - A click on a row picks it, and a click on a picked row unpicks it. The other rows stay as they are. Shift and a click picks a range.
  - A drag from an unpicked row picks every row it passes. A drag from a picked row unpicks them. A press on a column's control starts no drag.
  - While the list has focus, arrow keys move, and Space picks or unpicks.
  - All picks every row shown, and None unpicks every row. They stand over Kind and Title, with the count of rows picked and shown, such as `3/40`, Run Doctor and Search. Hovering the count lists the keys. Apply stands over Remove. In a narrow window they share a line over the names.
  - A click on a column then marks every picked row. A click on Locked makes them all the opposite of what the clicked row shows.

  Search looks for missing and better files (3.3) for the picked rows, and says how many are picked. With none picked it is off. It first lists what it will search, and what it leaves out with the reason: Locked (2.10) with nothing missing, queued already, or nothing to search. Confirming queues one search for each (8.43). An agent cannot start it.

  A mark on a row the filters hide still counts. Reset clears every mark, and so does Back to Library. Leaving the page with marks asks first.

  The line under the table says what Apply will do, in counts, such as 3 Profiles · 1 lock · 2 moves. It also shows each profile whose count changes and each media path whose used space changes, before and after. A removal changes the used space only while it deletes files.

  Apply opens one list of every change, in groups, with one confirmation that also covers the removals. The hardest to undo comes first: Removals, Keep, Replace, Moves, Profiles, Locked, Ignore.
  - Profiles and Locked each say how many searches they start, as the server plans them.
  - When the changes start a search, the switch Start searches and replacements stands under the list, with the count of all searches. It is on when the list opens. With it off, every change is made and nothing is searched.
  - Moves gives the size, and names why a move is refused.
  - Removals says files stay on disk. When the removal deletes files, the group reads Deletions and gives the size. A removal that is refused or holds no bytes gives neither.

  The button says Apply and delete when a removal deletes files, and Apply and remove when files stay.

  Confirming queues each change as a Task (8.39). A list of changes an agent queues starts no search. Cancel keeps every mark. A refused change is not queued. Its row reads Refused, the reason stands under it, and it keeps its mark.

  A row shows its Tasks while they wait or run, such as `Unlock queued`, or `Move 1 / 3` for several. The word names the running one, or else the next in line, and the numbers count that kind alone, without what ended before these were queued. A search put off to a later time is named last. The row shows Failed, and why under it, after any fails, until that one is queued again. Once all are done it shows nothing, and the mark is gone.

  Library Doctor works in this table too (8.48).
  - Tests: `a_titles_moves_are_counted_apart_from_a_search_put_off` (`crates/bowerbird-engine/src/task.rs`); `a_file_that_cannot_move_stays_whole_and_the_move_queued_again_lands_the_title` (`crates/bowerbird-engine/tests/tasks.rs`); `a_change_of_many_titles_with_its_searches_off_searches_nothing`, `an_agents_change_of_many_titles_starts_no_search`, `a_search_of_many_titles_searches_each_once_and_only_for_a_person` (`crates/bowerbird-engine/tests/profile_searches.rs`); picks, marks, Apply's list and the footer: `ui/scripts/organizer.test.ts`
  - Code: `Library` (`ui/src/pages/Library.tsx`), `Organizer` (`ui/src/pages/Organizer.tsx`), `ui/src/organizer.ts`, the Organizer section of `ui/src/style.css`
- **8.41** `title_list` gives these facts for each film and show, and the Library and the Organizer read them:
  - The media path it is listed under.
  - When it was added (1.11).
  - The HDR of its held files. It is `unread` when one file's HDR is not known, else `sdr` when one file has none.
  - Its size per hour, and the target of the level it meets, or of the first level when it is below every level. A show's are the average over its held episodes.
  - What its files would weigh at that target. The film's page shows the same size.
  - Whether the Wants better filter and the Warning filter would keep it, whether or not you filter.
  - What Library Doctor found (8.48).
  - Tests: `a_done_film_below_its_profile_wants_better_and_each_new_ask_searches_at_once` (`crates/bowerbird-engine/tests/held_below_profile.rs`); `the_list_and_the_page_give_one_target_the_first_levels_where_none_fits` (`crates/bowerbird-engine/tests/title_update.rs`); `ui/scripts/size-scale.test.ts`; `a_film_lists_what_the_organizer_sorts_and_filters_by_from_the_store_alone` (`crates/bowerbird-engine/tests/listed_title.rs`)
  - Code: `ListedTitle` (`crates/bowerbird-engine/src/operations.rs`), `held_rates` (`crates/bowerbird-engine/src/held_rate.rs`), `want::added_at`
- **8.42** A finished download of a film or show waits while a move of that film or show is being checked, queued or running. Bowerbird places it once the move ends, in the new place. So no file stays behind in the old place, and the move's list of files misses none.

  The other way round, a download that is already being placed refuses the move (8.33).
  - Tests: `a_download_finished_while_a_move_is_queued_is_placed_where_the_title_moved`, `a_download_finished_while_a_move_is_planned_waits_and_lands_with_the_rest` (`crates/bowerbird-engine/tests/placed_during_move.rs`)
  - Code: `Engine::start_file_work` (`crates/bowerbird-engine/src/engine.rs`), `Engine::move_busy` (`crates/bowerbird-engine/src/moving.rs`), `Engine::queuing` (`crates/bowerbird-engine/src/task.rs`)
- **8.43** A Task's kind reads `entity.action`. You or an agent queue these:
  - `file.move`: one file of a move (8.33).
  - `title.remove`: a removal.
  - `title.set_profile` and `title.set_locked`: a new profile, and Locked on or off.
  - `file.replace`, `file.ignore` and `file.keep`: what you do about a wrong file (8.48).

  Bowerbird queues `title.clean_up` and `season.clean_up` itself, when room is needed (5.56).

  Bulk work runs after every other kind. Of it, first look-ups go before the rest and wait for no search. Look-ups and searches together leave one of the four places free, but searches alone never hold back a look-up:
  - `media_path.scan`: one per media path, for a scan you ask for, the scan schedule or an added media path (8.2).
  - `title.lookup`: one per film or show not matched yet, for its first look-up (1.2, 8.6).
  - `title.refresh`: one per show, when you ask to look up every show again.
  - `title.search`: one per film or show, for Search in Organize Library (8.40), a save on the Tuner that starts its searches (2.20), Queue up upgrades when leaving Shadow (5.13), the schedule `search_again` (5.47), and a search that waits for trackers held back by their limits (3.38).
  - `title.search_missing`: one per film, and per season or single episode, for the search of everything missing after a tracker is added or a gap (3.2). Each has a time before which it does not start.
  - `title.preview`: one per film or show, for a search of the Library after a change on the Tuner (3.43).

  A film, show or media path has at most one Task of a bulk kind queued or running. Only `title.search_missing` can have several for a show. A Task that waits for its time does not count, so another search of its film or show runs before it. So a schedule that fires while its Tasks still wait queues none twice. Anything else you ask for waits only for what already runs, not for the bulk work queued.

  Each kind but `file.ignore` and `file.keep`, which end at once, quits by its own rule, and then fails and says why:
  - A copy that writes nothing for 10 minutes.
  - A removal or a cleanup that has not ended in 10 minutes.
  - A new profile, a Locked change, a Replace or a search that has not ended in an hour. Time spent waiting for a tracker's turn does not count. A search it started goes on.
  - A refresh whose call to the metadata source has no answer in 30 seconds.
  - A scan that reads no folder and no file header for 10 minutes. What it took in stays.

  A refresh of one film or show is no Task.

  A Task can be marked as background: `background` on the Task. No page shows, counts or cancels one. `task_list` gives them after the others and counts them in its totals by state, unless asked `without_background`. `task_cancel` with `all` leaves them, and one can still be canceled or run by its id. They run beside the other Tasks and hold none back.

  A Task is background only when all three hold:
  - Nobody asked for this one item. Run now on a schedule asks for the run, not for each Task it queues. A Task that you or an agent start for one film or show is never background.
  - It changes nothing that is yours: no file, download or request, and it searches no tracker.
  - Its failure needs nobody. It is tried again by itself, and what needs you becomes a Warning.

  Only work that is queued in bulk is marked: each `title.refresh` of the metadata refresh schedule (6.15) and each `title.lookup` of what a scan, or an import in bulk, brought (8.6). What such a Task finds to do is ordinary work, which pages show: a new season is searched as any missing one is (3.2).

  A stored Task of a kind this version does not know is not run, listed, counted or changed.
  - Tests: `library_scan_queues_a_scan_task_per_media_path_and_answers_before_it_runs` (`crates/bowerbird-engine/tests/bulk_tasks.rs`); `a_profile_change_queued_behind_scans_runs_before_them`, `first_look_ups_wait_behind_no_search_and_leave_a_place` (`crates/bowerbird-engine/src/task.rs`); `a_scan_that_reads_nothing_for_10_minutes_quits` (`crates/bowerbird-engine/tests/scan_quits.rs`); `refreshing_every_show_queues_a_task_per_show_and_each_says_how_it_went` (`crates/bowerbird-engine/tests/refresh.rs`); `a_profile_change_quits_after_an_hour_and_a_removal_after_10_minutes` (`crates/bowerbird-engine/src/task_handlers.rs`); `a_scan_schedule_fired_while_its_tasks_wait_queues_nothing_twice` (`crates/bowerbird/src/schedule_work.rs`); `tasks_whose_kind_has_no_handler_are_not_run_listed_counted_or_changed`; `scans_of_different_media_paths_run_together_in_places_of_their_own`, `a_change_of_files_runs_beside_no_scan_and_before_the_next` (`crates/bowerbird-engine/src/task.rs`); `background_tasks_are_listed_only_without_the_filter_and_no_page_counts_them`, `a_background_task_holds_back_no_task_of_its_title`, `a_season_a_background_task_finds_is_searched_by_an_ordinary_job`, `ended_background_tasks_go_after_30_days_though_one_still_waits` (`crates/bowerbird-engine/tests/metadata_refresh.rs`); `tasks_stored_under_an_old_kind_word_are_ignored_and_a_move_still_plans`; `task_add_takes_no_unknown_kind_and_no_second_move_of_a_waiting_file`
  - Code: `TaskHandler::bulk`, `TitleRefreshTask`, `MediaPathScanTask`, `Engine::queue_scans`, `Engine::queue_refreshes`, `LibraryScanOp` (`crates/bowerbird-engine/src/task_handlers.rs`); `kind_has_task`, `next_queued`, `TaskRecord::background` (`crates/bowerbird-engine/src/task.rs`); `ReadCount` (`crates/bowerbird-library/src/library_scan.rs`)
- **8.44** Bowerbird can read what was watched from Jellyfin and Plex. Each connection has one switch, Sync watch data, which is off until you turn it on. While any is on, the watch sync schedule reads the plays every 6 hours (3.7). Turning a switch on or off also runs it at once.
  - From Jellyfin it reads every film and episode it has, and what every user played of them.
  - From Plex it reads the same, in each film and show section, and what every account played. With the token of an account that does not own the server, Plex gives that account's plays alone. The token is kept as a secret.

  Bowerbird keeps for each film and show when it was last played, and how much of it was played. Plays from every user and every connection count together, and the latest play wins. A film is watched or not. A show counts the episodes you hold that were played.

  A film or show is matched by the ids both sides hold, never by name. An item that nothing matches is left alone. What one lists and nobody played is kept as never played, for automations (5.50); pages count it as not watched.

  Each run replaces what the run before kept, so a play taken back goes too. On Plex that holds for the owner alone: its history keeps the plays of the other accounts. Once every switch is off, what was kept is cleared. A run that fails keeps what was there. A run fails when one user, one Plex section or the Plex history has more than 1,000 pages of 500 items.

  `title_list` and `title_read` serve the result as `watched`. `title_list` can list only what was never watched, with `unwatched`, and can sort by the last play. In Organize you can filter and sort by it (8.45). No page shows when something was watched.
  - Tests: `a_pass_stores_each_titles_last_watch_and_how_much_was_watched`, `with_the_switch_off_a_pass_reads_nothing` (`crates/bowerbird/tests/engine_watched.rs`); `turning_a_jellyfins_or_plexs_watch_sync_on_runs_it_at_once`, `run_now_does_the_work_each_schedule_names` (`crates/bowerbird/src/schedule_work.rs`); `a_plex_pass_stores_every_accounts_plays_by_their_ids`, `with_jellyfin_and_plex_syncing_the_latest_play_of_either_wins` (`crates/bowerbird/tests/engine_watched.rs`); `an_items_ids_come_from_its_guids_and_plexs_own_is_skipped` (`crates/bowerbird/src/events/plex.rs`)
  - Code: `Jellyfin::watch_history` (`crates/bowerbird/src/events/watch_history.rs`), `Outlets::watch_history`; `watched::store` (`crates/bowerbird-wants/src/watched.rs`); `watch_sync`, `watch_sync_switched` (`crates/bowerbird/src/schedule_work.rs`); `PlexServer`, `Plex::watch_history` (`crates/bowerbird/src/events/plex.rs`), `Outlets::watch_history`; `watch_sync_switched` (`crates/bowerbird/src/schedule_work.rs`)
- **8.45** In Organize, you can filter and sort the Library by what was watched. This is there only while a Jellyfin or a Plex syncs watch data (8.44).
  - Never watched is a switch in the filters, beside Locked and Warning. It shows only films and shows that were never watched.
  - Last watched is a choice in Sort. It puts the latest play first, then those watched on an unknown day, then those never watched.

  The Library's cards never have the two.
  - Tests: `ui/scripts/library-filter.test.ts`
  - Waits on #14: a local run, by hand
  - Code: `useWatchSync` (`ui/src/common.tsx`), `libraryView`, `chipsOf`, `WATCHED_SORT` (`ui/src/library-filter.ts`)
- **8.47** A transport stream's running time is its last clock minus its first. This allows for the clock starting over once at its end, and needs only the start and the end of the file.

  That reading is wrong when a file was joined from clips whose clock restarts. Bowerbird checks further when:
  - The last clock is below the first.
  - The file would run slower than 1 Mbit/s over that time.
  - The reading packs more than twice the bytes a second that the start and the end of the file show.

  It then reads the clock at up to 40 evenly spaced places, 2 MiB each, and adds up the steady runs between the jumps. The bytes at a jump count at the pace of the steady runs. In the third case it keeps the longer of the two readings. So a file joined from two clips reads the two clips' sum, not about 26 hours.
  - Tests: `a_clock_that_restarts_reads_both_clips_added_up`, `a_restart_that_a_wrap_could_explain_reads_both_clips_added_up`, `a_clock_that_jumps_further_than_its_bytes_hold_reads_both_clips_added_up`, `a_straight_clock_makes_no_sample_read`, `a_clock_that_wraps_once_reads_straight`, `a_straight_clock_of_uneven_pace_reads_last_minus_first` (`crates/bowerbird-files/src/process/mpeg_ts.rs`)
  - Code: `mpeg_ts::read`, `Clocks::sampled` (`crates/bowerbird-files/src/process/mpeg_ts.rs`); `read_headers` (`crates/bowerbird-files/src/process/header_reader.rs`)
- **8.48** Library Doctor finds wrong files in the library and lets you act on them. Run Doctor in the Organizer (8.40) queues a scan of every media path. The list then sorts Findings first, an order only the Organizer has. When the scan ends, the number of films and shows with findings stands over the button, or No findings. A media path whose scan was refused is named there with the reason.

  A finding is one of five:
  - `short`: a film under half its listed running time (8.1).
  - `long`: a film half again its listed running time or more (8.1).
  - `unreadable`: a file whose headers do not parse, or that is empty or cut short (8.1). A file that could not be opened is no finding.
  - `no_audio`: a video with no audio track, or only commentary (5.40).
  - `duplicate`: two films or shows were kept apart (8.17), and both hold a file for the same film or episode. It reads Duplicate file.

  An episode is never `short` or `long`, because no running time of its own is stored for it.

  A row with a finding is tinted, and its title shows the finding, such as "Shorter · 16 mins instead of 2 hrs 27 mins". With several it shows the first and how many more. A click opens the row and lists its files:
  - Replace searches for the file again, past Locked and the upgrade threshold. The film or show stays Locked. The held file is replaced only by one that passes every check after download (5.42). In Shadow, Replace records the release it would take and fetches nothing (5.10). With the searches switched off (8.40), the file counts as missing, and waits for a feed or a search you ask for (3.2).
  - Ignore sets the finding aside until the file changes on disk. The row loses its tint and its place at the top. The file reads Ignored, with Unignore to bring the finding back.
  - Keep this stands on each file of a duplicate, in place of Replace and Ignore. Both files are listed with their path, size, resolution, HDR, language and score.

  Each is a mark like the Organizer's others. The line under the table counts them, and Apply queues one Task per mark.

  The Import tab lists a second video beside a held file in the same way. Keep this there queues the Task at once.

  Keep this makes the kept file the file of its film or episode. The other file leaves the Library. It is deleted while `storage.delete_files_of_removed_titles` is on. While that is off, it stays on disk and is ignored.

  When the other file belonged to the other film or show of a pair kept apart, nothing searches for it again. A film or show left with no file is removed, and the warning about the pair closes.

  Keep this is refused, and changes nothing, when:
  - The file to keep is missing or empty.
  - Both are one file.
  - The other is not known as a copy of the same film or episode. So it never drops one piece of a film (cd1, cd2) for another.
  - Bowerbird runs in Shadow and the setting would delete the other file.
  - The setting would delete the other file, but its media path is not loaded (8.4), or another film or show uses it.
  - The setting changed since the Task was queued. The Task fails and says so.
  - Tests: `a_scan_reads_a_film_short_long_or_unreadable_and_no_episode`, `a_not_merged_pair_reads_duplicate_until_one_side_is_kept`, `an_ignored_finding_stays_ignored_after_the_next_scan_and_returns_after_unignore`, `replace_on_a_locked_title_places_only_a_file_that_passes_the_checks` (`crates/bowerbird-engine/tests/library_doctor.rs`), `replacing_one_episode_plans_every_search_it_starts` (`crates/bowerbird-engine/tests/title_update.rs`), `replace_with_its_searches_off_waits_for_a_feed`, `keeping_one_of_two_videos_makes_it_the_films_file_and_drops_the_other`, `a_keep_that_could_lose_the_film_is_refused_and_changes_nothing`, `a_keep_checks_the_file_again_when_its_task_runs`, `a_keep_fails_when_deleting_changed_since_its_plan`, `keeping_one_piece_of_a_film_never_drops_another` (`crates/bowerbird-engine/tests/library_doctor.rs`)
  - Code: `doctor::findings`, `doctor::set_ignored`, `doctor::ask_replace` (`crates/bowerbird-library/src/doctor.rs`); `media_file::part_incomplete`; `warning::want_parts_again`, `warning::not_merged_pairs` (`crates/bowerbird-wants/src/warning.rs`); `Tracks::no_audio` (`crates/bowerbird-core/src/plugin/container_reader.rs`); `FileReplace`, `FileIgnore`, `FileKeep` (`crates/bowerbird-engine/src/task_handlers.rs`); `doctor::keep`, `FileCopy`; `Engine::keep_file`; `guard::clear_unrecorded`; `LibraryUnmatched::weigh_extras` (`crates/bowerbird-library/src/library_scan.rs`); `ListedTitle::findings`; `useDoctor`, `Opened`, `FindingWord` (`ui/src/pages/Organizer.tsx`); `fileMarked`, `keepMarked`, `filesOf` (`ui/src/organizer.ts`); `FileCopies` (`ui/src/file-copies.tsx`), `keepChange` (`ui/src/file-keep.ts`); `Copies` (`ui/src/import-screen.tsx`); `FINDINGS_SORT` (`ui/src/library-filter.ts`)
- **8.49** Bowerbird never follows a symlink that leads out of a download or a media path. The folder itself may be a symlink you set up, and a link that stays inside is followed.
  - A download with a file that leads out is not placed, and its job stops. This is checked when the download is read, and again as each file is linked, copied or moved.
  - A scan lists a video or folder that leads out as Links outside. It does not read it or take it in. You cannot identify it by hand or keep it over another file.
  - A file already recorded behind such a link stays recorded and is not called missing.
  - An import treats it as a file outside every media path (8.7).
  - Tests: `a_path_leads_outside_only_past_its_resolved_root` (`crates/bowerbird-core/src/confined.rs`); `a_symlink_leading_out_of_the_download_is_refused` (`crates/bowerbird-indexers/src/client_paths.rs`); `a_source_swapped_for_a_link_out_of_its_root_is_refused` (`crates/bowerbird-files/src/placer/placement.rs`); `a_download_swapped_for_a_link_after_it_was_listed_is_not_placed`; `a_later_volume_linked_from_outside_its_folder_is_not_read` (`crates/bowerbird-files/src/process/unpack.rs`); `a_symlink_out_of_the_media_path_is_listed_and_not_followed`, `a_video_linked_from_outside_is_never_a_moved_file`, `a_file_linked_from_outside_the_media_path_is_not_opened`, `an_nfo_linked_from_outside_the_media_path_is_not_read`; `a_file_linked_from_outside_its_media_path_is_outside` (`crates/bowerbird-compare/src/import/import_item.rs`); `a_keep_that_could_lose_the_film_is_refused_and_changes_nothing`; `nothing_outside_the_media_path_is_written_or_deleted`; `a_move_that_cannot_be_made_is_refused_with_its_cause_and_changes_no_file`
  - Code: `confined::leads_outside` (`crates/bowerbird-core/src/confined.rs`); `SourcePath::leads_outside` (`crates/bowerbird-core/src/plugin/placer.rs`); `entries` (`crates/bowerbird-library/src/library_scan.rs`)

## 9. Safety and access

- **9.2** Nobody uses Bowerbird without signing in. A person signs in by email, with a password or through OIDC, which is sign-in by an outside provider such as Google. An agent signs in after a signed-in person allows it.
  - While no account exists, on a new or an emptied Bowerbird, every page asks for the first one.
  - OIDC lets in only an email listed in `auth.oidc.allowed_emails`, or an email at a domain in `auth.oidc.allowed_domains`. One of the two lists must be filled in to turn OIDC on. A save that changes who signs in and leaves both empty is refused at the list.
  - An older Bowerbird could have OIDC on with both lists empty. It still starts, but OIDC then signs nobody in. A password still works, and one warning says what to fill in.
  - While password sign-in is on, no page shows the OIDC button until setup is finished (8.12), so a new Bowerbird's first account is made with an email and a password. After that the button shows, and it is disabled while both lists are empty. The one exception is password sign-in turned off (9.39): then the button always shows and is never disabled, because it is the only way to make the first account and to sign in.
  - A person OIDC lets in gets an account at the first sign-in, and Activity shows it. A person you removed is not added again this way: a signed-in person must add them first.
  - When a sign-in through OIDC fails, the sign-in page says why the sign-in was refused. Any other failure reads OIDC sign-in failed, and Bowerbird's log says why. The page never shows a reason that a link made by someone else carries.
  - However many people start an OIDC sign-in, Bowerbird asks the provider for its addresses about once an hour.
  - A person stays signed in for 30 days, then signs in again.
  - The last user cannot be removed.
  - An agent gets a token that lasts 90 days, unless you change `auth.token_lifetime`. After that the agent must ask again.
  - An agent's name is shown as one line of at most 64 characters, without hidden characters.
  - An agent publishes a document about itself. The document must be on the public internet, or on Bowerbird's own machine while `server.public_url` is there too. If that document says the agent can sign in only with a secret or key of its own, the sign-in is refused.
  - Tests: `setup_first_then_sign_in`; `an_oidc_sign_in_adds_its_user_once_and_checks_the_id_token`; `an_agent_logs_in_calls_and_is_refused_after_revoke_or_its_days`; `an_agent_signs_in_only_if_its_document_allows_no_secret_or_key`; `a_token_from_mcp_login_outlives_a_restart_and_ends_at_revoke`; `an_agents_name_is_one_short_line`; `a_removed_oidc_user_stays_removed_until_added_again`; `nobody_resets_another_users_password`; `ui/scripts/oidc-return.test.ts`; `the_oidc_button_waits_for_setup_and_is_disabled_while_it_lets_nobody_in`; `the_oidc_button_comes_once_setup_is_ended`; `oidc_needs_an_email_or_a_domain_to_let_in`; `an_email_signs_in_by_either_list_and_nobody_by_two_empty_ones`; `many_oidc_starts_ask_the_provider_once`
- **9.3** There are no roles. Every signed-in person and every agent can do everything, with these exceptions:
  - Nobody can change another person's password.
  - An agent cannot add or remove people, change a password, make a metrics token or revoke a token.
  - An agent cannot change who signs in, or where. That covers every `auth` setting and secret, `server.public_url`, `server.lets_encrypt.enabled` and `server.lets_encrypt_email`. The refusal tells the agent that a person does this on the web pages.
  - An agent cannot start a search of many films and shows with a save or a list of changes (2.20, 8.40), and cannot apply Library search (3.43).
  - A metrics token can only read the metrics (9.27).
  - Tests: `nobody_resets_another_users_password`; `a_token_does_not_manage_users`; `a_token_does_not_change_who_signs_in`; `a_profile_save_with_its_searches_on_searches_each_title_and_an_agent_may_not` (`crates/bowerbird/src/tuning_save.rs`); `apply_downloads_what_was_found_and_searches_nothing_again` (`crates/bowerbird-engine/tests/library_search.rs`)
- **9.4** The library, profiles and trackers are kept as files. Bowerbird writes those files when you or an agent saves a change. Agents never edit them on disk.
  - An agent makes every change through one save. Bowerbird checks the whole save first. If anything in it is refused, nothing is saved.
  - An agent can ask what a save would do before it saves. The answer lists each setting and field that would change, with its value before and after, each item added or removed, and each secret that would be deleted. For a secret it says only that it changes.
  - On the settings pages, adding or editing something opens its form. The changes wait there until you save.
  - Some changes save at once: a removal you confirmed, moving a media path up or down (5.35), the mode when setup's Import step goes on (8.12), and the Enabled tick in the list of trackers.
  - A save changes only what you edited. A change made elsewhere since you opened the form stays, for example in another tab or by an agent.
  - If the other change was to the same key, your save is refused at that key. An agent's save is refused so when it says what it read (`was`); otherwise it replaces the key.
  - Bowerbird judges a save by what it leaves behind. For example, one save can replace the only media path with two folders inside it.
  - The library as a whole can never be removed, by a page or by an agent. A media path is removed only by its own Remove.
  - No settings page shows which file holds a media path, profile or tracker.
  - Tests: `a_save_writes_records_and_notifies`; `the_only_media_path_is_replaced_by_two_inside_it_in_one_save`; `a_refused_save_sets_none_of_its_secrets`; `an_agent_changes_each_config_kind_over_mcp_and_a_mistake_names_its_field`; `settings_save_is_the_one_write_for_settings_config_and_secrets`; `a_plan_lists_what_its_save_changes_and_deletes`; `a_plan_hides_a_secret_value_typed_into_the_file`; `a_save_never_undoes_a_change_made_since_the_item_was_read`; `a_save_of_a_setting_changed_since_it_was_read_is_refused_at_its_key`; `two_media_paths_edited_apart_are_both_kept`; `a_part_both_changed_is_named_and_not_merged`; `ui/scripts/settings-save.test.ts`; `ui/scripts/tree.test.ts`; `the_library_is_never_deleted`
  - Code: `Config::save` (`bowerbird-settings/src/config/items.rs`); `SavedSettings::prepare_onto` (`bowerbird-settings/src/saved.rs`); `draftRead` (`ui/src/draft.ts`)
- **9.5** Bowerbird makes no backups of its own. Whatever backs up the machine must copy Bowerbird's state folder and secrets folder.
  - Copy them while Bowerbird is stopped, or from a filesystem snapshot.
  - Only the user Bowerbird runs as can read its database, settings and other files. So the backup must run as that user or as root.
  - Back up the key that opens the secrets in a different place from the secrets.
  - Bowerbird deletes old history after a while (3.7). It never deletes history that an open request or an open question still needs.
  - Tests: `events_before_the_cutoff_go_unless_something_still_needs_them`; `the_database_is_its_owners_alone_one_an_older_build_made_included`; `a_written_file_is_its_owners_alone`
- **9.7** A secret is a key, passkey or password. Bowerbird stores every secret encrypted and never shows it. It sends a secret only to the address the secret was saved for.
  - Each secret belongs to one tracker or one setting. If the address redirects to another site, the secret does not go along.
  - An address is its scheme, host and port. A tracker's secrets go to the tracker's own address and to the other hosts its Adapter lists. On the tracker's own host they go to no other scheme or port, except in a magnet, which may name any port there.
  - When a site moves from http to https, give the tracker the new address and type its secrets again. Until then, a release whose link takes a key to the new address is dropped. A redirect there from a release's link is followed without the tracker's cookies and headers.
  - A release's link shows a placeholder where the tracker's key belongs. Only the download request to that tracker carries the real key. If the link holds no key and the tracker takes one in a header, that header goes with the download request.
  - A save that moves an address to another scheme, host or port needs the secret typed again. So does a save that uses a stored secret at another address. For an `http://` tracker, so does another proxy, because a proxy can read what goes through it unencrypted.
  - An agent must also give the secret again when it sets an address where there was none. A new tracker is the exception.
  - An agent must give a tracker's secrets again when its save lets the tracker reach a new host. That is so when the tracker's Adapter gains a host, and when the tracker moves to an Adapter that lists another one. A person's save needs no secret for this.
  - A test of a tracker that is not saved yet, or whose changed form reaches another site, uses only the values given with the test. If a stored secret would be needed, the test names that secret and does not send it. A test of the download client's unsaved values refuses what a save of them would refuse.
  - Bowerbird has secrets of its own, such as the key that signs sign-ins. No setting can use them.
  - Tests: `every_spelling_is_marked_and_filled_back`; `every_spelling_a_site_echoes_is_marked`; `a_saved_secret_goes_only_where_its_saved_tracker_does`; `a_secret_goes_to_its_trackers_own_port_only`; `hosts_hold_the_scheme_and_port`; `a_request_url_keeps_its_secrets_off_the_host`; `a_marked_link_is_filled_and_its_redirect_to_a_magnet_followed`; `a_key_in_a_header_goes_with_a_link_that_holds_none`; `a_link_on_a_site_with_a_form_gets_the_session_and_the_header`; `the_indexers_own_values_are_marked_wherever_they_sit`; `a_redirect_to_another_host_carries_no_header_and_no_referer`; `a_redirect_elsewhere_carries_no_secret_there`; `a_moved_address_needs_its_secret_again`; `a_token_that_lets_a_tracker_reach_a_new_host_gives_its_secrets_again`; `a_value_inside_a_marker_of_no_known_name_is_marked`; `an_adapter_reads_its_url_as_it_wrote_it_and_no_marker_or_cookie_of_the_site`; `a_redirect_to_a_host_that_holds_a_value_is_refused_without_naming_it`; `a_magnet_sending_a_marker_off_the_hosts_is_dropped`; `a_key_bowerbird_was_never_given_is_not_kept`; `a_secret_moves_with_its_scheme_host_or_port_and_not_its_path`; `a_stored_secret_with_no_address_gets_one_from_a_person_only`; `a_test_sends_no_stored_secret_to_another_site`; `the_signing_key_is_no_client_secret`
  - Code: `DownloadLink::marked`, `IndexerProtocol::fetch_link`, `bowerbird_http::redact`, `Indexers::reaching_further`
- **9.8** Every setting has a place on the settings pages, and a saved setting applies at once, with these exceptions:
  - `server.mode`, `server.public_url` and the `auth.oidc` settings need a restart. The setting's question mark says Restarts and why. Bowerbird restarts itself 3 seconds after the save.
  - During that restart every open page counts down, and says when Bowerbird is back.
  - A call already sent to the download client finishes with the old settings.
  - A token already given keeps the lifetime it was given with.
  - `server.listen`, the address Bowerbird answers on, cannot be changed by a save, because a wrong value could lock you out. Change it in the settings file or the environment.
  - The folder where Bowerbird keeps its data is chosen only when Bowerbird starts.
  - Tests: `a_saved_setting_restarts_serve_and_is_in_force_after`; `a_restart_waits_three_seconds_counting_down_on_the_live_stream`; `ui/scripts/restart-line.test.ts`; `ui/scripts/field-marks.test.ts`; `a_saved_setting_restarts_the_binary_in_place`; `one_refused_value_saves_nothing_and_a_good_save_outlasts_a_restart`; `pinned_keys_are_refused`; `every_setting_and_config_kind_has_one_settings_subpage`; `the_download_client_follows_its_saved_settings`; `a_live_key_saved_restarts_nothing`; `a_saved_jobs_length_applies_at_the_next_run`; `a_saved_address_is_the_one_the_next_test_asks`; `a_saved_address_is_read_at_the_next_round`; `a_saved_token_lifetime_applies_to_the_next_token_only`; `the_source_choice_and_tmdb_apply_at_the_next_call`; `a_saved_level_applies_to_the_next_line`; each test in `crates/bowerbird-engine/tests/saved_settings.rs`
  - Code: `ui/src/settings-homes.json` puts each setting on its page
- **9.9** Activity names who did each thing: a person by name, an agent by its token's name, or Bowerbird itself.
  - The history names who picked a release that a person picked, and who canceled a download.
  - A line about a user shows the name that user had at the time. The names stay after a user, a token, a tracker or an automation is removed.
  - Adding a film or show from search makes one line. The match made with it gets no line of its own.
  - A match reads Matched, not Updated.
  - Clearing refused releases says how many were cleared.
  - Saving settings, a media path, a profile, a tracker or a server names each key that changed, with its value before and after. For example: `film_points` 100 → 200.
  - A changed secret shows only its key, never a value. A changed group, a list of groups, or a text over 80 characters also shows only its key.
  - The Event filter lists the kinds of event in groups: Wants, Downloads, Library, Warnings, Trackers and Settings. Choosing a group shows every event in it.
  - Tests: `each_write_names_its_caller_by_session_and_by_token`; `adding_or_changing_a_user_logs_who_did_it`; `a_removed_user_and_their_token_keep_their_names`; `the_event_of_a_deleted_automation_keeps_its_name`; `names_read_the_events_of_each_name_given`; `an_update_names_the_fields_it_changed`; `changed_fields_name_each_dotted_field_that_differs`; `an_update_tells_each_value_but_a_secrets_and_deletes_the_one_it_unnames`; `a_save_tells_each_keys_value_before_and_after`; `changed_values_tell_each_value_and_hide_a_secret_fields`
  - Code: `EVENTS` (`ui/src/pages/Activity.tsx`): a new Event fails the typecheck until it has a group
- **9.10** One key opens every secret. The person who installs Bowerbird provides that key, or provides an empty folder in which the first start makes one.
  - Bowerbird refuses to start when secrets exist and their key is missing or does not open them.
  - Bowerbird never makes a new key while secrets already exist.
  - Tests: `a_fresh_start_makes_the_key_once_and_a_restart_loads_it`; `secrets_without_their_key_refuse_naming_both_and_make_no_key`; `no_key_and_no_usable_key_folder_refuses_naming_it`
- **9.11** Bowerbird refuses to start when its database holds data in a form it does not know. The error says to wipe the database. Bowerbird does not run on such data and does not try to rewrite it.
  - Tests: `a_table_of_an_older_shape_refuses_to_start_and_says_wipe`; `a_body_it_cannot_read_names_table_and_id_and_says_wipe`
- **9.12** Bowerbird does not start when it finds a setting name it does not know. The name may be misspelled, or an older version may have used it. For example, a misspelled `server.mode: shadow` never starts a Bowerbird that acts on your library.
  - This holds for `settings.yaml`, for the files of the library, profiles and trackers, and for environment variables written like a setting.
  - The error lists every such name with its file or variable. It adds the known name it looks like, when one is close.
  - Other environment variables that start with `BOWERBIRD_` are left alone.
  - A variable that tries to set a secret does not stop the start (9.40).
  - An upgrade does not stop on a setting that version 0.4.104 or a later one saved in `settings.yaml`. If the setting has a new name, the start moves its value there. If the setting is gone, the start removes it from the file.
  - Some older names still work. At a start, Bowerbird rewrites the old files of trackers and Adapters, their rate limits, old profiles and old ranking settings under today's names. The variables `BOWERBIRD_SERVE__LISTEN`, `BOWERBIRD_SERVE__MODE`, `BOWERBIRD_AUTH__PUBLIC_URL` and `BOWERBIRD_SERVER__METRICS` still set their settings.
  - An unknown name added to `settings.yaml`, or to a library, profile or tracker file, while Bowerbird runs is ignored. The next save of that file takes it out.
  - A missing setting never stops the start. When a feature is on and lacks a setting it needs, the feature stays off, and one warning names the setting until it is set or the feature is turned off. This covers OIDC, Let's Encrypt, Prowlarr, and the stored Sonarr and Radarr. For example, OIDC that is on without `auth.oidc.issuer` signs nobody in. A feature that is off may lack anything.
  - A save that turns a feature on without a setting it needs, or clears one it needs, is refused at the setting. A save about something else is not.
  - Bowerbird reads `settings.yaml` only when it starts. A save on a settings page writes the whole file from the settings Bowerbird has, so an edit made to the file since the start is lost.
  - Tests: `an_unknown_key_in_the_file_refuses_naming_file_key_and_the_closest`; `an_unknown_variable_refuses_naming_it_and_the_closest`; `a_known_file_and_environment_start`; `the_names_a_deploy_sets_keep_setting_their_moved_keys`; `an_old_name_refuses_the_start_and_is_not_ignored`; `a_start_drops_the_settings_no_longer_there_and_keeps_the_values_of_the_rest` (`crates/bowerbird/src/gone_settings.rs`); `a_file_with_every_setting_an_older_build_saved_starts_and_sets_each_one` (`crates/bowerbird/src/older_state.rs`); `an_unknown_key_in_an_item_refuses_naming_file_key_and_the_closest`; `a_save_writes_the_whole_file_whatever_it_holds`; `two_saves_checked_together_do_not_overwrite_each_other`; `an_unknown_key_edited_in_while_running_is_left_out_and_a_save_drops_it`; `a_config_key_no_field_names_refuses_the_start`; `a_store_with_old_names_refuses_the_start_naming_each_key`; `the_first_start_renames_indexers_to_trackers_once`; `an_old_profile_loads_meaning_the_same`; `a_profile_saved_before_judges_as_it_did`; `a_start_goes_on_without_a_setting_a_feature_needs_and_names_it`, `a_save_completes_or_clears_an_oidc_block_that_lacks_a_setting` (`crates/bowerbird/src/settings_needed.rs`)
- **9.13** Settings > Connections shows each stored Sonarr, Radarr, Jellyfin and Plex as one row, with its name and address. Its state shows beside its Connect.
  - The state is a check when the server answers. Otherwise it is a cross, with what is wrong beside it.
  - The page tests every server when it opens, after a save, and when you press Connect. A test calls only the address saved for that server.
  - Adding or changing a Sonarr or Radarr asks for its address and its key. The key is never shown. If you leave the key empty, the stored key stays.
  - Removing a Sonarr or Radarr also deletes its key, unless another setting uses that key.
  - Tests: `a_test_says_whether_each_stored_connection_answers`; `a_test_reads_each_server_in_the_client_state_words`; `a_test_reads_each_plex_in_the_client_state_words`
  - Code: `ui/src/pages/CompareConnections.tsx`, `ui/src/connection-row.tsx`, `ui/src/compare-connection.ts`, `ui/src/reach.tsx`; `compare_test` (`bowerbird-compare/src/operations.rs`); `jellyfin_test`, `plex_test` (`bowerbird/src/events/operations.rs`)
- **9.14** A form changes nothing until you press its Save, and every Save has Cancel beside it.
  - Cancel puts every changed field back. On a page it is off until something changed, as Save is. A setting put back as it was is no change, also when the file does not name it. In a dialog Cancel stays on, because it closes the dialog. While a save runs, it is off in both.
  - Escape cancels a dialog. If something was changed, the dialog asks first. On a page, leaving with unsaved changes asks first too.
  - Escape in one field of a page never silently drops what you changed in the others.
  - Enter never saves a form.
  - In a list of texts or of a tracker's rules (4.10), Enter opens the next empty row.
  - In a list of choices, such as `engine.languages`, nothing is added until you pick a choice. The box offers only choices that are not in the list yet. Typing narrows them, and Enter takes the last one left.
  - A value you must give has an asterisk after its name, on every page. While it is empty, Save stays off. The field says Required once you leave it. The pages before the app show no asterisk, because every field there must be given: sign-in, the first account, and your name. The Sign in button stays on, and an empty field says Required when you press it.
  - A Torznab tracker's API key must be given, unless No API key under it is on.
  - The page of a new Tracker shows one Add Tracker and one Cancel.
  - Escape closes the dialogs Choose, Change match and Move to, wherever the cursor is.
  - Tests: `a_save_with_the_unchanged_form_of_a_secret_keeps_it`; `errors_name_the_nested_key_in_the_fields_words`; `ui/scripts/cancel-off.test.ts`, `ui/scripts/settings-save.test.ts`
  - Waits on #14: a local run, by hand
  - Code: `withEdit` (`ui/src/draft.ts`); `AddBox`, `choicesMatching`, `ListInput` (`ui/src/fields.tsx`)
- **9.15** A new password needs at least 10 characters. There is no maximum and no rule about which characters. This holds at setup, when you change your password, and when you add a user.
  - A shorter password that was set before this rule still signs in.
  - At setup and when you add a user, the password is typed twice. Save waits until the two agree. If they differ, the second box says Passwords differ.
  - You change your own password on Settings > Sign-in and Tokens. You type the new one in the Password row and press Save. The current password is not asked for.
  - A new password signs you out everywhere, revokes your agents' tokens, and ends any agent sign-in that is not finished. The page signs you in again with the new password. A metrics token stays (9.27).
  - A forgotten password cannot be reset. Another signed-in person can remove you and add you again with a new password. You can also sign in through OIDC (9.39). If neither is possible, Bowerbird must be wiped and set up again.
  - While password sign-in is on, about 10 tries a minute and 100 an hour are allowed, for everyone together. Right and wrong passwords both count.
  - A try over the limit is refused before its password is checked, and the page says in how many seconds to try again. With these limits the wait is at most 36 seconds.
  - You change the limits with `auth.password.tries` and `auth.password.hourly_tries`. A restart clears the count. OIDC and setup have no such limit.
  - A display name has at most 64 characters, and a longer one is refused. The header and the table of users cut a long name short with an ellipsis.
  - Add User explains what an email address looks like when the typed one is not valid.
  - Tests: `a_display_name_over_the_limit_is_refused`, `a_name_nobody_typed_is_cut_to_the_limit`; `setup_refuses_a_password_shorter_than_10_characters`; `a_new_password_shorter_than_10_characters_is_refused`; `a_new_password_ends_every_session_of_its_user_at_once`; `a_new_password_ends_codes_not_yet_redeemed`; `ten_sign_ins_a_minute_then_one_each_6_seconds`; `after_an_hour_of_attempts_the_next_fits_within_36_seconds`; `over_the_limit_no_password_signs_in_and_oidc_does`
  - Code: `ui/src/words.ts`, `ui/src/pages/Account.tsx`, `ui/src/pages/SignIn.tsx`; `operations::display_name`, `user::display_name_cut` (`bowerbird-auth`)
- **9.16** A page address that names nothing reads Page not found, and the page looks the same everywhere. That covers an unknown path, also for a person who is not signed in, and an address of a film, show, request, warning, tracker or adapter whose id is wrong. Its one button opens the library. A closed warning also reads Page not found, because Bowerbird keeps no page for closed warnings.
  - Tests: `ui/scripts/address.test.ts`
  - Waits on #14: a local run, by hand
  - Code: `itemId`, `WantAddress` (`ui/src/App.tsx`); `addressedId` (`ui/src/nav.ts`); `NotFound` (`ui/src/not-found.tsx`); `TrackerPage` (`ui/src/pages/TrackerPage.tsx`); `WarningPage` (`ui/src/pages/Warnings.tsx`)
- **9.17** Each setting has one name, its key. The key is the same on the page, in the files and for agents, and the page shows it whole.
  - A setting has one question mark that says what the setting does. A setting whose key says it all, such as `auth.oidc.client_id`, has none.
  - The question mark also says File when the value is saved in the settings file. It says Restarts when a change restarts Bowerbird (9.8).
  - A setting that cannot be changed says why in words under it, such as one that an environment variable or a start flag sets. A secret can always be changed (9.40).
  - A setting left at its default shows the default as its value.
  - A setting you type into, with no value and no default, shows an example in the form it takes. A plain number shows no example, because the example could be read as the value in force.
  - Tests: `every_typed_key_has_an_example`; `every_key_the_settings_form_shows_is_described`; `every_tracker_field_has_one_section_on_its_page`; `the_schema_serves_the_defaults_in_force`
  - Code: `originMark` (`ui/src/field-marks.ts`); `FieldEditor` (`ui/src/fields.tsx`); `Profile` (`bowerbird-core/src/profile.rs`)
- **9.19** A secret's field never shows the secret or its length, and works the same on every page.
  - The field is empty when nothing is stored. It shows a fixed row of dots when something is stored.
  - Clicking the field empties it so you can type a new value. If you leave it empty, the dots come back and the stored secret stays. A typed value replaces the stored one at Save.
  - To remove a secret that a setting can do without, press Backspace or Delete in the emptied field and save. The secret is then deleted too, unless something else uses it.
  - A field left empty uses the secret stored under its own name, such as `tmdb.api_key`, and then shows the dots. So a new tracker can be saved with empty secret fields when its secrets are already stored.
  - No field says Set, Unset or Missing. A secret of the wrong form is refused at its field when you save.
  - Tests: `a_new_tracker_takes_the_secrets_set_under_its_own_names`, `a_setting_takes_the_secret_set_under_its_key_until_removed`
  - Code: `take_own_secrets` (`bowerbird-settings/src/field.rs`), `secretNamed` (`ui/src/secret-typed.ts`)
- **9.20** When you name a new profile, media path or server on the settings pages, the name becomes valid as you type.
  - Letters turn lowercase and lose their accents. A space turns into `-`. Brackets and other signs are dropped, except `.`, `_` and `-`.
  - A name never starts with `.`, `_` or `-`, and stops at 100 characters.
  - If the name is taken, the field says Taken and the add button waits.
  - The name `new` is refused for every kind of item, because the page that adds one has that address, as in `/settings/trackers/new`. An item already stored as `new` keeps working, but only an agent or its file can change it.
  - Tests: `ui/scripts/words.test.ts`, `ui/scripts/tuner.test.ts`; `an_adapter_saved_under_the_id_new_is_refused`, `a_tracker_saved_under_the_id_new_is_refused`, `a_profile_saved_under_the_id_new_is_refused`
  - Waits on #14: a local run, by hand
  - Code: `typedName` (`ui/src/words.ts`); `is_file_stem` (`crates/bowerbird-core/src/id.rs`)
- **9.21** No message pops up to say that an action worked. The page shows the result: the new row, the changed value, or a check beside Save. What the page does not show stands where the action was taken, such as why a search started nothing.
  - Adding from search closes the search.
  - A schedule you start with Run now reads Running until its result shows.
  - Scan in the library reads Running until the scan ends. Then the Library's head says when it was scanned, or why the scan was refused. Activity says what the scan found.
  - Waits on #14: a local run, by hand
  - Code: `SaveCancel` (`ui/src/save-cancel.tsx`); `Dialog`, `FormPage` (`ui/src/form.tsx`); `searchedNothing` (`ui/src/title-head.tsx`); `DONE_LABEL`, `RUNNING_LABEL` (`ui/src/words.ts`)
- **9.25** Every list, settings and form page has the same head. The page's name comes first, with one count or state beside it, and tabs sit on the line below. The button that adds to a list names what it adds, such as Add Tracker. It stands at the end of the list's heading, or of the page's name when the list has no heading of its own. A list with no rows shows no column labels. The page of a film or show and the sign-in page have heads of their own.
  - Waits on #14: a local run, by hand
  - Code: `PageHead`, `ListHead` (`ui/src/page-head.tsx`); `FieldKey`, `ListInput` (`ui/src/fields.tsx`)
- **9.26** Reasons and names read in plain words, the same on every page.
  - The reason a search took nothing gives counts. For example: 12 meeting no Level of the Profile, 1 already refused.
  - A tracker reads by its name.
  - A language with a region reads by that region, such as Portuguese (Brazil) or Spanish (Latin America). Agents get the same words.
  - Each metadata source has one name: TMDB, TheTVDB or Relay. The relay is named with the source it serves, as Relay (TMDB). Settings > Metadata names the source asked now for films and for shows.
  - A film or show the metadata service cannot match reads No match. For a file, Not found means a scan could not find it.
  - Tests: `missed_reasons_read_as_words`; `an_install_that_set_its_sources_keeps_them` (`crates/bowerbird/src/fresh_metadata.rs`); `ui/scripts/words.test.ts`; `a_regional_language_reads_by_its_region`; `a_choice_titled_in_the_schema_is_served_by_name`
  - Code: `RuledOut::words`, `Missed::write_words`; `MissedWords` (`ui/src/missed-words.tsx`), `dotJoined`, `NO_MATCH_LABEL`, `METADATA_SOURCE_LABEL`, `sourceWords` (`ui/src/words.ts`); `Routing::shows`, `SystemInfoOutput::shows_source`; `useSources` (`ui/src/attribution.tsx`); `language_words` (`bowerbird-core/src/language.rs`); `Field.choice_names` (`bowerbird-settings/src/field.rs`); `choiceWords` (`ui/src/words.ts`)
- **9.27** Bowerbird serves its metrics at `/metrics`, unless `server.metrics.enabled` is off. Turned off, that address answers Not found. A change applies at the next read.
  - A monitoring tool must sign in like everyone else, by sending a token.
  - A person makes a metrics token for that tool on Settings > Sign-in and Tokens. The token can only read `/metrics`.
  - The token is shown once. It never expires, unless the person gives it a lifetime when they make it. A lifetime cannot be changed later. Once it is over, the token is refused as an unknown one is, and it leaves the list of tokens.
  - The list says when each token ends, or Never.
  - A metrics token also ends when it is revoked on that page or the person who made it is removed. A new password does not end it.
  - Tests: `the_metrics_take_a_session_or_a_token`; `no_operation_is_reachable_without_signing_in`; `the_metrics_switch_turns_the_endpoint_off_and_on`; `a_live_key_saved_restarts_nothing`; `a_metrics_token_reads_the_metrics_and_nothing_else`; `a_metrics_token_lasts_until_it_is_removed`; `a_metrics_token_given_a_lifetime_ends_after_it`; `ui/scripts/token-lifetime.test.ts`
  - Code: `metrics_router` (`bowerbird/src/observability/exporter.rs`)
- **9.29** A refused value looks the same on every form: on a settings page, in a dialog and at sign-in. The reason stands under the field, in red, and starts with a capital letter.
  - The reason says what the field takes. For example: an absolute path, like /media/films.
  - The page checks a value when you leave its field, or when you stop typing for a moment. The server checks it again at the save. A value over a limit gets the same words both times.
  - Sign-in sent with an empty field says Required under that field.
  - When a save is refused, each reason shows at the key it names. A list shown as raw text lists each reason below it, with its key.
  - When two media paths overlap, the open form says so once.
  - A reason goes away when you change its value. A reason about a value you did not change goes at your next change to the same item.
  - A key named inside a reason is shown in code font.
  - Tests: `a_refusal_says_what_its_field_takes`; `commanding_refusals_are_found`; `a_refused_media_path_names_the_example_its_field_shows`; `a_refused_path_names_the_example_its_field_shows`
  - Code: `FieldError` (`ui/src/fields.tsx`); `useSubmit` (`ui/src/pages/SignIn.tsx`); `ValidationError` (`bowerbird-core/src/config.rs`); `Field::check`, `Field::wording` (`bowerbird-settings/src/field.rs`); `invalid` (`ui/src/fields.tsx`)
- **9.31** A tracker, profile or other item whose file has a refused value is left out, and reads Invalid. It says in words what was refused. In a list with a State column, Invalid is the state. In any other list it follows the name. A file that is not valid YAML reads Not valid YAML instead. A tracker that is left out, or whose key is missing, shows its Enabled tick faded.
  - Tests: `ui/scripts/words.test.ts`
  - Waits on #14: a local run, by hand
  - Code: `ItemTrouble` (`ui/src/common.tsx`); `itemTroubleWord` (`ui/src/words.ts`)
- **9.32** Red means one of three things: a refusal or a problem, a button that deletes, or a switch or tick that is on. Red never marks the page you are on, a pressed filter, the control you are in, a download in progress, a wanted episode or a level's target. The film strip on Page not found is the one drawing in red.

  With color off, in the browser's high-contrast mode, these still differ by shape or fill:
  - a switch that is on and one that is off
  - a pressed button and the others
  - the page you are on and the other pages
  - an episode being downloaded and one you hold
  - Waits on #14: a local run, by hand
  - Code: `Checkbox` (`ui/src/checkbox.tsx`); the `forced-colors` block in `ui/src/style.css`
- **9.34** Every build of Bowerbird has one version, written `X.Y.N`. The version is fixed when the build is made, and nothing in the environment it runs in changes it.
  - `X.Y.0` is written in `Cargo.toml`, where the third number is always 0. N counts the merges to main since that version last changed.
  - So a new `X.Y` is an edit of that one version, with the `Cargo.lock` lines that follow from it, and nothing else.
  - `--version`, `system_info`, the MCP server info, the logs and the metrics all state the version. Every request to a tracker, a relay or a metadata service names it. A relay states its own version at `/about`.
  - A build that was given no version reads `X.Y.0+unstamped`. A build of a branch reads `X.Y.0+branch`. Against a relay's minimum version, both count as `X.Y.0`.
  - Tests: `.github/version-test.sh`; `the_built_binary_states_its_built_in_version_whatever_its_environment` (`crates/bowerbird/tests/version.rs`); `a_build_with_no_version_handed_in_states_it_is_unstamped`; `a_relay_minimum_reads_this_builds_version`; `the_version_is_the_workspaces_x_y_0_and_stated_from_one_constant`; `every_binary_stamps_and_only_its_own_crate_reads_the_stamp`; `every_request_names_bowerbird_and_its_version`; `a_served_pace_is_the_addresss_rate_limit`
  - Code: `.github/version.sh`; `build::version()`, `build::stamp`, `build::Version` (`bowerbird-upstream/src/metadata_types/build.rs`); `image.yml`, `relay.yml`; [docs/release.md](docs/release.md)
- **9.36** Settings > Advanced lists every secret by name, never its value.
  - Last used says when Bowerbird last read the secret to use it. By says what used it, such as a tracker by its name, or Sessions. A secret not used since Bowerbird started has an empty Last used and an empty By. One that a setting names and that has no value reads Not set. Listing the secrets does not count as a use.
  - Only a secret that nothing uses can be deleted there.
  - A save that leaves a secret unused also deletes it. This happens when you delete a tracker or a connection, or empty the secret's field. A secret that something else still uses stays. A tracker's delete dialog says so, an agent gets the names of the deleted secrets, and Activity names each one.
  - `auth.session_signing_key` is Bowerbird's own secret: the key that signs sign-ins. So is `webhook.signing_key`, which signs webhooks (5.53).
  - Tests: `a_read_for_use_keeps_its_time_and_user_and_a_listing_keeps_nothing` (`crates/bowerbird-secrets/src/secrets.rs`); `secret_list_shows_a_last_use_and_a_listing_keeps_none` (`crates/bowerbird/src/settings_save.rs`); `a_deleted_tracker_takes_the_secrets_only_it_used`; `a_removed_connection_takes_its_key_with_it`; `a_setting_takes_the_secret_set_under_its_key_until_removed`; `an_update_tells_each_value_but_a_secrets_and_deletes_the_one_it_unnames`
  - Code: `Secrets::get`, `Secrets::peek`, `Secrets::last_use` (`bowerbird-secrets/src/secrets.rs`); `SecretList` (`bowerbird-settings/src/config/secret_operations.rs`); `By` (`ui/src/pages/Secrets.tsx`)
- **9.37** `server.public_url` is Bowerbird's DNS name: the address people open. You set it in Settings > Advanced, under Server. It may stay empty, but three things need it: OIDC, Let's Encrypt (9.42) and agents signing in over MCP.
  - OIDC and Let's Encrypt cannot be turned on while the DNS name is empty. The page draws the switch disabled, and its question mark says why.
  - The DNS name cannot be cleared while OIDC or Let's Encrypt is on. The refusal shows at the field and names one that is on.
  - Both rules hold on the page and in `settings_save`. A start with either one on and no DNS name goes on with it off, and a warning names `server.public_url` (9.12).
  - Without the DNS name, agents cannot sign in over MCP and there is no MCP address.
  - Every address Bowerbird states about itself for MCP is built from the DNS name, whatever address a request came in on.
  - Settings > Sign-in and Tokens shows two addresses to copy: the MCP address, and the Redirect URL. The Redirect URL shows only while OIDC is switched on. It is the DNS name followed by `/sign-in`. You allow it at the OIDC provider.
  - Tests: `oidc_needs_a_public_url_by_every_way_it_is_set`, `the_dns_name_cannot_be_cleared_while_oidc_is_on`, `the_dns_name_cannot_be_cleared_while_lets_encrypt_is_on`, `oidc_cannot_be_turned_on_without_the_dns_name`, `lets_encrypt_cannot_be_turned_on_without_the_dns_name` (`crates/bowerbird/src/settings_save.rs`); `every_address_mcp_login_states_starts_with_the_dns_name_whatever_the_host`, `without_a_dns_name_mcp_login_states_no_address` (`crates/bowerbird-auth/src/routes.rs`)
  - Code: `password_sign_in::joint_check` (`crates/bowerbird/src/password_sign_in.rs`); `Auth::new` (`bowerbird-auth/src/auth.rs`); `ServerSettings::needs` (`crates/bowerbird/src/server_settings.rs`); `Server`, `RedirectUrl` (`ui/src/pages/SettingsBlocks.tsx`); `McpLogin::new` (`bowerbird-auth/src/mcp_login.rs`); `McpAddress` (`ui/src/pages/Account.tsx`)
- **9.38** Only one Bowerbird runs on a state folder at a time. A second `serve` on the same folder stops at once with an error that names the folder. The second one starts no work, runs no schedule and writes nothing.
  - A `serve` that was killed leaves nothing behind that stops the next start.
  - Two Bowerbirds with different state folders run side by side.
  - A start stops when Bowerbird may not write the state folder, or the key folder while it holds no key. The error names the folder, its owner, the user Bowerbird runs as, and the `chown` or `chmod` that fixes it. A folder mounted read-only says that instead. A secrets or cache folder it may not write gets the same words in the log, and the start goes on.
  - The command `bowerbird secret` works while `serve` runs, because it never opens the database.
  - Tests: `a_second_serve_on_one_folder_ends_naming_it_and_the_first_keeps_answering`, `a_serve_killed_without_a_clean_end_leaves_nothing_that_stops_the_next`, `two_state_folders_run_side_by_side`, `a_refused_serve_writes_nothing` (`crates/bowerbird/tests/one_instance.rs`); `a_wrong_owner_is_told_from_a_read_only_mount`, `only_a_folder_the_start_writes_stops_it` (`crates/bowerbird/src/folders.rs`); `a_second_lock_on_one_folder_fails_naming_it_and_another_folder_does_not` (`crates/bowerbird/src/state_lock.rs`)
  - Code: `StateLock::take` (`crates/bowerbird/src/state_lock.rs`)
- **9.39** Password sign-in is on by default. You can turn it off with `auth.password.enabled`, but only while OIDC is on. OIDC is turned on and off with `auth.oidc.enabled`. Both are on Settings > Sign-in and Tokens.
  - Someone signed in with a password cannot turn password sign-in off. That takes a person who signed in through OIDC, which proves that OIDC works.
  - In the same way, only a person who signed in with a password can turn OIDC off. An agent can do neither (9.3).
  - A switch you cannot change is drawn disabled, and its question mark says why.
  - OIDC cannot be turned off while password sign-in is off.
  - When Bowerbird starts with password sign-in off and OIDC off, or on without a setting it needs (9.12), a password signs in, so that someone can.
  - The settings file and the environment can turn either one on or off, whoever signed in. That is the way back in when the provider is gone.
  - While password sign-in is off, no password signs in, and none can be set or changed. The Password row and the limits are hidden, and the sign-in and setup pages show only the OIDC button, also before setup is finished (9.2). Stored passwords are kept and work again once it is on.
  - Turning password sign-in off applies at once and signs nobody out. Tokens stay valid too.
  - OIDC turned off keeps its settings. OIDC has no Remove.
  - While both are on and OIDC lets someone in, one warning suggests turning the password off. A dismissed warning stays dismissed. The warning closes when password sign-in or OIDC goes off.
  - For data stored by an older version, OIDC settings without `enabled` count as on. A sign-in that does not say how it was made counts as made with a password.
  - Tests: `only_a_session_made_by_oidc_turns_password_sign_in_off`, `password_sign_in_is_off_only_while_oidc_is_on`, `only_a_session_made_with_a_password_turns_oidc_off`, `an_older_store_starts_with_oidc_on_and_password_sign_in_on`, `one_warning_suggests_turning_the_password_off`, `a_token_does_not_change_who_signs_in` (`crates/bowerbird/src/password_sign_in.rs`); `with_password_sign_in_off_only_oidc_sets_up_and_signs_in` (`crates/bowerbird-auth/src/routes.rs`); `a_session_that_does_not_say_how_it_was_made_reads_as_password` (`crates/bowerbird-auth/src/credential.rs`)
  - Code: `AuthSettings::needs`, `AuthSettings::oidc_on`; `Auth::password_sign_in`, `Auth::passwords_on`; `SignInLimit`; `Claims::Ui`'s `by_oidc`; `Caller::OidcUser`; `password_sign_in::joint_check`, `PasswordSignIn` (`crates/bowerbird/src/password_sign_in.rs`); `SignInMethods` (`ui/src/pages/SettingsBlocks.tsx`)
- **9.40** There are three ways to set a secret: you type it on a settings page, an agent sends it in a save, or you run `bowerbird secret set` on the machine. Bowerbird encrypts the secret before it stores it. The environment and `settings.yaml` never set one.
  - A secret put in an environment variable does not stop the start. Bowerbird ignores it, logs its key, and raises one warning that names the key.
  - A secret field can always be changed, even when the environment fixes the settings around it. A secret stored earlier keeps working.
  - A group of settings that misses a secret it needs breaks nothing else. For example, OIDC without its client secret shows no button on the sign-in page. The button works once the secret is typed.
  - Tests: `a_value_in_a_secret_field_of_settings_yaml_is_left_out_at_load` (`crates/bowerbird/src/secret_values.rs`); `the_environment_sets_no_secret_and_one_sealed_before_keeps_working` (`crates/bowerbird/tests/sessions.rs`); `the_environment_sets_no_secret_field_and_a_save_still_can` (`crates/bowerbird-settings/src/saved.rs`); `a_secret_a_pinned_group_names_is_set_and_sealed` (`crates/bowerbird-settings/src/config/operations.rs`); `single_sign_on_waits_for_its_client_secret_and_the_next_sign_on_sends_it` (`crates/bowerbird-auth/src/routes.rs`)
  - Code: `Settings::build`, `Own` (`bowerbird-settings/src/settings.rs`, `field.rs`); `mark`, `SavedSettings::prepare` (`bowerbird-settings/src/saved.rs`); `Auth::oidc` (`bowerbird-auth/src/auth.rs`)
- **9.42** Bowerbird can get its own HTTPS certificate from Let's Encrypt. The switch is in Settings > Advanced, under Let's Encrypt, as `server.lets_encrypt.enabled`. It needs your email, in `server.lets_encrypt_email`, and turning it off keeps the email. An install that has an email stored and no switch reads as on. A change applies without a restart. Turning it on agrees to Let's Encrypt's subscriber agreement. It has these needs and effects:
  - The DNS name (9.37) must be an `https://` address with a name, not an IP address. Otherwise the switch is refused on the page and in `settings_save`. A start whose settings hold it anyway goes on with Let's Encrypt off, and a warning names `server.public_url` (9.12).
  - Port 443 of that name must reach `server.listen`, Bowerbird's own port. Let's Encrypt checks the name there, by the method called TLS-ALPN-01. It uses no port 80 and no DNS provider.
  - Until the first certificate arrives, only plain HTTP works on that port. From then on a plain HTTP request gets nothing but a redirect to the same page at the DNS name over HTTPS.
  - The certificate and the account's key are kept as secrets, so a restart serves the same certificate at once.
  - While the switch is on, the page says Requesting or Failed. A certificate in use shows only when it ends. Failed shows Let's Encrypt's reason, or why the request could not be made. Bowerbird waits up to two minutes for a check, so a slow failure still shows its own reason. `system_info` gives the same in `certificate`.
  - While the switch is off, Bowerbird never calls Let's Encrypt and serves no HTTPS. A run of the `certificate` schedule then says `off`.
  - Tests: `lets_encrypt_needs_an_https_dns_name_and_an_email` (`crates/bowerbird/src/server_settings.rs`); `the_switch_decides_lets_encrypt_and_without_one_the_email_does` (`crates/bowerbird/src/server_settings.rs`); `an_older_trackers_seeding_and_an_email_without_a_switch_read_as_on` (`crates/bowerbird/src/older_state.rs`); `the_certificate_is_asked_at_start_and_when_the_switch_turns_on` (`crates/bowerbird/src/lets_encrypt/tests.rs`); `lets_encrypt_gets_a_certificate_and_serves_https_with_it`, `lets_encrypt_renews_when_a_third_of_its_lifetime_is_left` (`crates/bowerbird/src/lets_encrypt/tests.rs`); `a_failed_request_shows_its_reason_and_backs_off`, `a_slow_check_is_waited_for`, `lets_encrypt_gets_a_certificate_and_serves_https_with_it` (`crates/bowerbird/src/lets_encrypt/tests.rs`); `with_the_switch_off_nothing_changes` (`crates/bowerbird/src/lets_encrypt/tests.rs`)
  - Code: `ServerSettings::needs` (`crates/bowerbird/src/server_settings.rs`); `run_when_on` (`bowerbird/src/lets_encrypt.rs`); `LetsEncrypt` (`ui/src/pages/SettingsBlocks.tsx`); `Listener`, `told_apart`, `door` (`bowerbird/src/https.rs`); `LetsEncrypt::request`, `Certificates` (`bowerbird/src/lets_encrypt.rs`); `LetsEncrypt::state` (`bowerbird/src/lets_encrypt.rs`); `LetsEncrypt::run`, `Listener::accept` (`bowerbird/src/lets_encrypt.rs`, `bowerbird/src/https.rs`)
- **9.44** The `certificate` schedule renews the certificate when a third of its lifetime is left. For a 90-day certificate that is 30 days before it ends. The schedule runs once a day, at start, and when the Let's Encrypt switch turns on.
  - After a failed request, Bowerbird asks again at the next daily run or at a restart, and never sooner than a wait. The wait is 1 hour after the first failure, then 2, 4, 8, 16 and at most 24 hours.
  - A restart, the switch and Run now do not skip the wait.
  - Bowerbird uses its kept account again. If Let's Encrypt no longer knows that account, Bowerbird makes a new one in the same request.
  - Tests: `lets_encrypt_renews_when_a_third_of_its_lifetime_is_left`, `a_failed_request_shows_its_reason_and_backs_off`, `an_account_the_server_no_longer_knows_is_made_again` (`crates/bowerbird/src/lets_encrypt/tests.rs`)
  - Code: `renew_at`, `back_off`, `LetsEncrypt::run` (`bowerbird/src/lets_encrypt.rs`); `SCHEDULE_DEFAULTS` (`bowerbird-engine/src/schedules/defaults.rs`)
- **9.47** Settings > Advanced lists, under Matching, the checks against a wrong release or a wrong file that you can turn off. Each has a switch and a short explanation. Each is on by default, and turning one off applies at once:
  - `matching.refuse_unrelated_name` and `matching.refuse_names_in_other_languages` (4.2). With the first one off, a release whose id agrees is taken without comparing its name.
  - `matching.refuse_film_under_half_length` (5.4)
  - `matching.refuse_one_disc_of_a_set` (5.17)
  - `matching.refuse_replacement_of_other_length` (5.42)

  The check for samples is not listed here. It decides which file of a download is the film, not whether the film is the right one.
  - Tests: `a_live_key_saved_restarts_nothing`; the engine test of each key, named in its statement
  - Code: `Matching` (`ui/src/pages/SettingsBlocks.tsx`); `MatchingSettings` (`bowerbird-engine/src/matching_settings.rs`)
- **9.49** After an upgrade with a changed UI, an open tab loads the new UI the next time you go to another page or setup step. While a page holds changes you have not saved, it waits until you have saved or left them. A reload always gets the newest UI.
  - Tests: `a_page_is_never_kept_and_an_answer_names_the_ui`; `a_built_ui_is_named_by_a_script_it_serves` (`crates/bowerbird-ui/src/lib.rs`); `ui/scripts/newer-ui.test.ts`; `ui/scripts/setup-arr.test.ts`
  - Code: `serve`, `name_ui` (`bowerbird-ui/src/lib.rs`); `loadsNewUi` (`ui/src/newer-ui.ts`); `navigate`, `useCarried` (`ui/src/router.tsx`)

## 10. Not yet

- **10.1** Bowerbird never takes a season pack by itself while the season is still airing. Those episodes arrive one by one. You can still pick such a pack (4.8).
  - On a running show, an episode with no air date counts as still airing, unless 6.1 counts it as out. On a show that has ended, such an episode does not hold the pack back.
  - Tests: `a_release_holds_the_parts_it_names`; `a_pack_waits_for_every_episode_to_be_out_and_is_never_taken_over_one_left_out`
- **10.3** There is no usenet. Bowerbird downloads only torrents, through qBittorrent, Transmission 4.0 and later, Deluge 2.0 and later, or rTorrent 0.9.8 and later.
  - Tests: `every_download_client_is_a_torrent_client`

## Retired numbers

These numbers are never used again.

- ~~**1.10** What the Library lists.~~ Merged into 1.8.
- ~~**1.17** Added from the search.~~ Merged into 1.2.
- ~~**1.19** Best release seen.~~ Merged into 1.18.
- ~~**1.20** Sorting Wants.~~ Merged into 1.12.
- ~~**1.21** Counts on Wants.~~ Merged into 1.12.
- ~~**1.22** What Removed shows.~~ Merged into 1.7.
- ~~**1.23** Counts leave out removed files.~~ Merged into 1.7.
- ~~**1.25** Held episodes of other seasons.~~ Merged into 1.3.
- ~~**1.26** Typed filters.~~ Merged into 1.11.
- ~~**1.27** What the page offers.~~ Merged into 1.35.
- ~~**1.28** Taking out a season that downloads.~~ Merged into 1.5.
- ~~**1.31** Searching a canceled request.~~ Merged into 1.29.
- ~~**1.32** A running download on the card.~~ Merged into 1.18.
- ~~**1.33** No new lookup when asking for more.~~ Merged into 1.4.
- ~~**1.34** Order of the seasons.~~ Merged into 1.3.
- ~~**1.36** The Pick Release dialog.~~ Merged into 1.13.
- ~~**1.38** State and download facts on a card.~~ Merged into 1.18.
- ~~**1.39** Matching by ids.~~ Merged into 1.2.
- ~~**2.5** The score decides upgrades.~~ Merged into 2.3.
- ~~**2.15** How levels are shown.~~ Merged into 2.2.
- ~~**2.16** Cinema recordings.~~ Merged into 2.2.
- ~~**2.17** Setting no profile.~~ Merged into 2.11.
- ~~**3.5** A search you ask for.~~ Merged into 3.2.
- ~~**3.13** Asking past the saved answer.~~ Merged into 3.12.
- ~~**3.14** At most once an hour.~~ Merged into 3.12.
- ~~**3.15** Still not listed.~~ Merged into 3.12.
- ~~**3.16** Backlog search after a restart.~~ Merged into 3.2.
- ~~**3.18** A session the site ended.~~ Merged into 3.17.
- ~~**3.19** Changed user name or password.~~ Merged into 3.17.
- ~~**3.20** Sessions are never stored.~~ Merged into 3.17.
- ~~**3.21** A removed tracker.~~ Merged into 3.17.
- ~~**3.24** A feed poll that fails.~~ Merged into 3.1.
- ~~**3.27** A tracker's fields.~~ Merged into 3.8.
- ~~**3.28** A settings file that does not load.~~ Merged into 3.17.
- ~~**3.29** What the last run says.~~ Merged into 3.7.
- ~~**3.30** Working and Not checked.~~ Merged into 3.26.
- ~~**3.32** A film not found by its id.~~ Merged into 3.23.
- ~~**3.33** How a name is sent.~~ Merged into 3.23.
- ~~**3.34** The free sign-in after a start.~~ Merged into 3.22.
- ~~**3.36** Schedules that follow a setting.~~ Merged into 3.7.
- ~~**3.40** Calls lost at a restart.~~ Merged into 3.39.
- ~~**3.41** Searches held back by limits.~~ Merged into 3.38.
- ~~**4.7** Singles from one search.~~ Merged into 4.5.
- ~~**4.16** Published before it aired.~~ Merged into 4.13.
- ~~**4.17** Published just after airing.~~ Merged into 4.13.
- ~~**4.18** Episode name in the release.~~ Merged into 4.13.
- ~~**4.19** Number the aired order lacks.~~ Merged into 4.13.
- ~~**4.21** Episode in no aired season.~~ Merged into 4.13.
- ~~**4.22** Placed under aired numbers.~~ Merged into 4.13.
- ~~**4.23** Keeping the last orders.~~ Merged into 4.13.
- ~~**4.24** Season asked by other seasons.~~ Merged into 4.14.
- ~~**4.25** Shows with no other order.~~ Merged into 4.13.
- ~~**4.26** Calls for one episode.~~ Merged into 4.14.
- ~~**4.27** Judging what it finds.~~ Merged into 4.14.
- ~~**4.28** Unsure on the show page.~~ Merged into 4.20.
- ~~**4.29** Release lists ask the same.~~ Merged into 4.14.
- ~~**4.30** Packs in an episode's list.~~ Merged into 4.14.
- ~~**4.31** Reading at fetch stands.~~ Merged into 4.15.
- ~~**4.32** Files past the aired season.~~ Merged into 4.15.
- ~~**4.33** Files under another order.~~ Merged into 4.15.
- ~~**4.34** Files that fit two orders.~~ Merged into 4.15.
- ~~**4.35** Special inside a season.~~ Merged into 4.15.
- ~~**4.36** Part of a finished season.~~ Merged into 4.15.
- ~~**4.37** Unsure pack not added.~~ Merged into 4.20.
- ~~**4.38** Picking an Unsure pack.~~ Merged into 4.20.
- ~~**4.39** File in no order.~~ Merged into 4.15.
- ~~**4.40** Packs with no other order.~~ Merged into 4.13.
- ~~**4.42** When its files disagree.~~ Merged into 4.41.
- ~~**4.43** Such a pack as a magnet.~~ Merged into 4.41.
- ~~**4.44** Cost of a refused pack.~~ Merged into 4.41.
- ~~**4.46** Search for a named pack.~~ Merged into 4.45.
- ~~**4.47** Picking a pack from a list.~~ Merged into 4.45.
- ~~**4.48** Number no aired season has.~~ Merged into 4.45.
- ~~**4.49** Row says what a pick does.~~ Merged into 4.45.
- ~~**5.16** Show names in a file name.~~ Merged into 5.4.
- ~~**5.19** Verdict on the Compare page.~~ Merged into 5.18.
- ~~**5.20** Fill, higher or same level.~~ Merged into 5.13.
- ~~**5.22** Counts in Switch to Active.~~ Merged into 5.13.
- ~~**5.23** Episodes listed after their grab.~~ Merged into 5.18.
- ~~**5.24** Short episodes.~~ Merged into 5.4.
- ~~**5.26** A Compare search that takes nothing.~~ Merged into 5.25.
- ~~**5.27** What differs.~~ Merged into 5.12.
- ~~**5.28** Why they grabbed.~~ Merged into 5.21.
- ~~**5.33** When a download reads Stopping.~~ Merged into 5.32.
- ~~**5.34** How a canceled job reads.~~ Merged into 5.15.
- ~~**5.36** Why a download is stuck.~~ Merged into 5.32.
- ~~**5.37** qBittorrent not answering.~~ Merged into 5.30.
- ~~**5.38** Unmanaged and the rule's link.~~ Merged into 5.8.
- ~~**5.41** The Explain example.~~ Merged into 5.35.
- ~~**5.43** No audio or only commentary.~~ Merged into 5.40.
- ~~**5.46** Comparing tags.~~ Merged into 5.7.
- ~~**6.2** When an episode is out.~~ Merged into 6.1.
- ~~**6.4** Newly announced episodes.~~ Merged into 1.3.
- ~~**6.6** What counts as out.~~ Merged into 6.1.
- ~~**6.9** Premiere dates.~~ Merged into 6.1.
- ~~**6.10** Episodes with no air date.~~ Merged into 6.1.
- ~~**6.11** Look-ups of films not out yet.~~ Merged into 6.3.
- ~~**6.12** First episodes of a new show.~~ Merged into 6.8.
- ~~**6.13** Look-ups past the saved answer.~~ Merged into 6.3.
- ~~**7.7** A tracker's latest failure.~~ Merged into 7.4.
- ~~**7.8** The Warnings page.~~ Merged into 7.6.
- ~~**7.12** Forgetting a refused release.~~ Merged into 7.11.
- ~~**7.15** One tracker down in a search.~~ Merged into 7.14.
- ~~**7.16** Warnings for agents and title pages.~~ Merged into 7.10.
- ~~**8.16** Import while not mounted.~~ Merged into 8.7.
- ~~**8.18** First read of a history.~~ Merged into 8.15.
- ~~**8.19** New films and shows each poll.~~ Merged into 8.15.
- ~~**8.21** Following the upgrades switch.~~ Retired: an import follows no upgrades switch (8.20).
- ~~**8.22** Upgrades that stop at Locked.~~ Merged into 2.10.
- ~~**8.23** What the import check lists.~~ Merged into 8.7.
- ~~**8.24** A media path added again.~~ Merged into 8.13.
- ~~**8.25** Locked files want nothing better.~~ Merged into 2.10.
- ~~**8.26** A waiting upgrade ends.~~ Merged into 2.10.
- ~~**8.28** A placed film or show stays placed.~~ Merged into 8.13.
- ~~**8.30** Titles below.~~ Merged into 8.3.
- ~~**8.34** Save path apart from media paths.~~ Merged into 8.31.
- ~~**8.35** The promise shown at Add.~~ Merged into 8.5.
- ~~**8.37** No match on a card.~~ Merged into 8.27.
- ~~**8.46** Watch data from Plex.~~ Merged into 8.44.
- ~~**9.6** Who writes the files.~~ Merged into 9.4.
- ~~**9.18** The library is never removed.~~ Merged into 9.4.
- ~~**9.22** The Event filter.~~ Merged into 9.9.
- ~~**9.23** Changed keys in Activity.~~ Merged into 9.9.
- ~~**9.24** Adding a choice to a list.~~ Merged into 9.14.
- ~~**9.28** Where a value comes from.~~ Merged into 9.17.
- ~~**9.30** Languages with a region.~~ Merged into 9.26.
- ~~**9.33** The reserved name new.~~ Merged into 9.20.
- ~~**9.35** A value over its limit.~~ Merged into 9.29.
- ~~**9.41** The MCP address.~~ Merged into 9.37.
- ~~**9.43** How Let's Encrypt checks the name.~~ Merged into 9.42.
- ~~**9.45** The certificate's state.~~ Merged into 9.42.
- ~~**9.46** Let's Encrypt switched off.~~ Merged into 9.42.
- ~~**9.48** Secrets of a deleted tracker.~~ Merged into 9.36.
- ~~**10.6** Nothing runs against a real library until you say so.~~ Removed: how a person works, not what Bowerbird does; when a library is first scanned is 8.12.
- ~~**10.7** The web UI does not offer numbering an anime by absolute episode number until it works on a real one.~~ Removed: shown live on a real anime; the web UI offers anime (3.35).

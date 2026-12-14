# Invariants against their tests

Each invariant in [`INVARIANTS.md`](../INVARIANTS.md), and the Aims, with the code that makes it true and the test that fails when it breaks. **Mutated** names the change made to that code to watch the test fail; a test that still passes with the behavior removed proves nothing. Rows without one were checked by reading the test. Audited on main at caa8ec1 (#307).

A change that moves one of these updates its row. Behavior statements and their tests are in [`BEHAVIORS.md`](../BEHAVIORS.md).

## Invariants

| # | Code | Test | Mutated |
|---|---|---|---|
| 1 One Library | `Library::of` (`bowerbird-core/src/library.rs`) reads the one item `library`; `Library::refuse_id` refuses any other at load and save | `a_library_under_another_id_is_refused_at_check_and_load` | another id accepted |
| 2 Everything has an id | `id::check` (`bowerbird-core/src/id.rs`); `ReleaseId::of` | `parse_refuses_another_entity_or_a_bad_body`; `release_id_is_deterministic`; `no_operation_carries_an_integer_id` | body length unchecked |
| 3 Nobody is anonymous | `routes::authenticate` (`bowerbird-auth`); `live::still_valid` (`bowerbird-events`) re-checks an open Live stream | `no_operation_is_reachable_without_signing_in`; `anonymous_paths_are_fixed`; `setup_first_then_sign_in`; `forged_expired_and_revoked_sessions_get_the_same_answer`; `a_session_outlives_a_restart_and_ends_at_sign_out_or_a_new_password`; `a_new_password_ends_every_session_of_its_user_at_once`; `removing_a_user_ends_their_sessions_and_tokens_at_once`; `a_live_stream_ends_within_a_tick_of_its_credential` | no credential after setup let through |
| 4 Every indexer call is rate limited | `HttpClient::send_limited` (`bowerbird-http`), or `send_in_turn` with the `Turn` only `HttpClient::turn` gives; `RateLimiter` | `a_hundred_searches_at_once_leave_at_the_configured_rate`; `a_pause_is_honored_until_it_ends_and_spares_other_services`; `a_restart_mid_burst_grants_no_fresh_burst`; `a_spent_daily_quota_waits_for_the_next_day_across_a_restart`; `every_request_to_an_indexer_waits_its_turn`; `a_paused_indexer_sends_nothing_by_any_path`; `indexer_requests_go_through_the_rate_limit` | `wait_turn` skipped; the Store not kept (`keep_rate_limits`); `send_raw` or `follow_link` sending with `HttpClient::send` |
| 5 One Rust binary: no temporary folder | `temp_store = MEMORY` in `store::open` (`bowerbird-store/src/store.rs`) | `a_store_creates_no_temporary_file` (`bowerbird-store/tests/temp_files.rs`) | `temp_store` left at its default |
| 6 No plaintext secrets: a Release link | `mark_unlisted` (`bowerbird-core/src/access.rs`) in the Contract check (`bowerbird-indexers/src/listing.rs`) against the script's `plain_params` | `a_key_under_an_unlisted_name_is_never_stored_and_a_path_key_is_marked`; `a_link_with_an_unlisted_key_is_dropped_naming_it`; `every_place_a_key_may_sit_is_marked_unless_listed` | the Contract's `mark_unlisted` check removed |
| 6 No plaintext secrets: a value typed into a Secret name field at load | `drop_secret_values` (`bowerbird-settings/src/field.rs`), run by `Settings::claim` and by `AnyKind::drop_secret_values` (`bowerbird-config/src/config.rs`); a save writes it out of `settings.yaml` (`SavedSettings::prepare`) | `a_value_in_a_secret_field_of_settings_yaml_is_left_out_at_load` (every Secret field from `settings_get`'s Fields); `a_secret_name_under_its_section_loads`; `a_value_in_a_config_items_secret_field_is_never_answered_or_logged` | the settings check let any value through; the Config check let any value through; the save kept the left-out key |
| 6 No plaintext secrets: a refused Config item is not shown back | `item`, `hide` and `check_loaded` (`bowerbird-config/src/config.rs`) | `a_refused_items_secret_field_is_not_answered` (`bowerbird-config/tests/refused_item.rs`) | `hide` made a no-op; the load's Secret-not-its-own refusal kept for an unset name |
| 6 No plaintext secrets: a Secret renamed at the first start | `rename_secrets` (`bowerbird/src/tracker_rename.rs`) renames each `indexer.*.age` file to `tracker.*.age` and never reads it | `the_first_start_renames_indexers_to_trackers_once`; `a_start_after_only_the_secrets_were_renamed_ends_up_the_same` (`bowerbird/tests/kept_state.rs`) | rename skipped; never reading it checked by reading `rename_secrets` |
| 6 No plaintext secrets: URL fields | `url_field::check` (`bowerbird-core/src/url_field.rs`) in each URL field's `validate` | `a_url_carrying_a_credential_is_refused_unechoed` | userinfo let through |
| 7 Shadow is one switch: read once at start | `ServeSettings::mode` (`bowerbird/src/serve.rs`) read once in `run` and passed by value as `bowerbird_core::Mode` | `a_saved_mode_restarts_serve_and_the_next_start_runs_in_it`; `a_newer_build_reads_every_kept_row` (an old store reads `active`) | `Mode`'s default made Shadow: both fail |
| 7 Shadow is one switch: asked only where listed | `MODE_ASKED` (`bowerbird/tests/source_rules.rs`) | `the_mode_is_asked_only_where_listed` | an `is_shadow()` added to `system.rs`: fails naming it |

## Aims

| Aim | Code | Test | Mutated |
|---|---|---|---|
| Few dependencies, patched automatically: known vulnerabilities watched for | `advisories.yml` daily on main, opening or updating one `security` issue (`.github/report-advisories.sh`); ci.yml's `cargo deny` and `UI advisories` on every PR | none: CI run | slab 0.4.10 and lodash 4.17.20 pinned (#953): both checks failed in CI and in `advisories.yml`, which opened #965 and updated it on the next run instead of opening a second |

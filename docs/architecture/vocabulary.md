# Vocabulary

Every concept in Bowerbird has one name, and this page lists them all. Read it before you name a type, a table column, a setting or anything on a page. Without it the same thing gets two names, and a search for one misses the code that uses the other.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/vocabulary-dark.svg">
  <img src="../diagrams/vocabulary-light.svg" alt="A title may have a want, and has a profile and its parts. The want's scope covers parts. For a part that is missing or could be better, a job searches trackers, takes the best release that fits the profile and downloads it. A good download becomes a media file that stores the part; a bad one becomes a refusal.">
</picture>

These are the main nouns. Most other terms describe a part of this path, a state on it, or a setting that changes it.

**To look a term up**, search this page for the word, or for a name you saw in the code. Each row gives the term as prose writes it, its Rust or UI names, its `snake_case` names (tables, columns, JSON fields, operations, settings), and what it means. A blank cell means the obvious form: `Want`, `want`. A row says what the concept is. How it works is in [the notes](README.md) and [BEHAVIORS.md](../../BEHAVIORS.md); what an operation does is in its own description.

**To add a term**, first search here for the word: it may be taken, or the concept may have a name already. Then add one row to the section it belongs to, in the pull request that brings the concept in. Say what it is in one or two sentences, and name anything it could be confused with ("Not a refusal"). A concept never gets a second name. When a name changes or goes, change or delete its row.

## Case on pages

Bowerbird's own nouns are plain words: [rule 81](../design-language.md#words-hints-and-states). `ui/scripts/copy-check.mjs` reads the row, so keep its shape.

| Case | Words |
|---|---|
| Plain noun | adapter, automation, client secret, condition, download, download client, episode, event, feed, file, film, folder, job, key, level, library, list, log level, media path, metadata source, priority, profile, refusal, release, rule, scan, schedule, season, secret, session, setting, shadow, show, state, tag, task, theme, title, token, tracker, trigger, user, user name, want, warning, webhook |

## Model

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Id | `WantId`, `bowerbird_core::id`, `made_at` | `id`, `<entity>_id` | What names a stored thing: `<entity>_<17 letters and digits>`, which sorts by when it was made. A thing defined in config is named by its file. |
| Want | `Want`, `WantId`, `WantDetail`, `ListedWant`, `WantSort`, `want::StateCount` | `want`, `want_id`, `by_state`, `summary` | A title's one request, kept for its whole life: a scope, under the title's profile. `WantDetail` is what `title_read` serves, `ListedWant` what `title_list_wanted` serves. |
| Change | `engine::Changed` | `change` | What a write changed, in a few words, on its event and its answer; null when nothing changed. Not a config change. |
| Not searched | `NotSearched` | `not_searched`, `no_tracker`, `not_loaded`, `not_matched`, `read_only`, `no_place`, `canceled` | Why a want's parts cannot be searched now. Only `title_search` answers `canceled`. |
| Unplaceable | `Unplaceable`, `UnplaceableOf`, `NoMediaPath`, `no_media_path_at_all`; UI `NO_MEDIA_PATH_LABEL` | `unplaceable`, `no_media_path` | A title whose files have nowhere to go: its media path is read-only, or no media path takes it. Nothing is added, searched or placed for it. |
| Save (a title) | `TitleUpdate`, `SavePart`, `SaveRefusal`, `SaveSearch`, `SaveMove`, `SeasonDeletion`, `CanceledDownload`, `SeasonChange` | `title_update`, `seasons_deleted`, `airing` | Everything a person changed on a title's page, in one call; one refused part refuses it all. |
| Move to | `Engine::move_title`, `Engine::move_file`, `TitleMoveOutput`, `MoveFile`, `MoveMethod`, `MoveRefused` | `title_move`, `title.moved`, `move`, `rename`, `copy`, `by_rules`, `offered` | A person's ask to move a title's folder to another media path. Its Changed means the files differ from the plan's, not `engine::Changed`. |
| Held | `TitleSummary::held`, `want::IN_LIBRARY` | `held` | A title with at least one live media file. These are what the library is. |
| Removed | `Title::removed`, `Known::removed`, `Known::kept` | `removed`, `removed_at`, `title_delete`, `title.removed`, `files_not_found`, On disk | A title taken out of the library and hidden from lists. Asking for it again brings it back. The files it left are `kept`, shown as On disk. |
| Title | `Title`, `TitleId`, `TitleSummary`, `PartCounts`, `TitleSort` | `title`, `title_id`, `title_list`, `title_read`, `metadata_at` | The film or show a want points at, or one a scan adopted. `TitleSummary` is a title with its `PartCounts`; a title is filled once a metadata source has filled it in (`metadata_at`). |
| Poster | `Title::poster`, `TitleMetadata::poster` | `poster` | The URL of a title's picture, as the metadata source gives it. |
| Genre | `Title::genre`, `TitleFacts::genre` | `genre` | A title's main genre: the first one its metadata source lists, in the source's own word. |
| Rating | `Rating`, `Title::rating`, `TitleFacts::rating` | `rating` | The score the metadata source's users give a title, out of 10 to a tenth. Absent when there is none. |
| Votes | `TitleFacts::votes` | `votes` | How many people rated a title at the metadata source. Search ranks by it, as a sign of how well known the title is. |
| Name languages | `TitleFacts::name_languages` | `name_languages` | How many languages a title's name is translated into at the metadata source. It stands in for votes where the source counts none; it says nothing about audio. |
| Warning | `Warning`, `WarningId`, `WarningKind`, `WarningAnswer`, `WarningDetail`, `warning::Subject`, `warning::Answered` | `warning`, `warning_list`, `warning_get`, `warning_answer`, `warning.raised`, `warning.answered`, `warning.closed` | Something a person should decide, about one title, media path, tracker, source or setting. Its kinds are `WarningKind`. |
| Described | `title::DESCRIBED`, `want::forget_described`, `event_log::forget_described_before` | | What a metadata source says of a title beyond its name. No event stores it. |
| Dismissed | `Dismissal`, `Warning::dismissed` | `dismissed`, `warning_dismiss`, `warning.dismissed` | A warning set aside. It is still open and can be answered. |
| Restored | `Event::WarningRestored` | `undo` on `warning_dismiss`, `warning.restored` | A dismissed warning a person brought back. |
| Hard error | `HardError`, `HardErrorKind`, `TrackersCause` | `hard_errors` (`system_info`), `download_client`, `media_paths`, `media_path_defaults`, `trackers`, `missing`, `client`, `none_on`, `none_working` | A state in which Bowerbird cannot do its work until a person fixes something. Never stored. Not a warning. |
| Tag | `Tag`, `TagOrigin`, `TitleTag`, `Title::tags`, `Tag::MAX_CHARS`; UI `tagOf` | `tag`, `tags`, `origin`, `title_list_tags`, `tags_added`, `tags_removed`, `title.tags_updated` | A plain lowercase word about a title (`standup`, `1990s`), with `-` between words. Its origin is `automation`, `added` or `removed`, or in an older store `classifier` or `rule`; not a setting's origin. |
| List | `List`, `ListId`, `ListSource`, `Lists`, `Readers`, `TitleRecord::lists`, `Identity` | `list`, `list_identity`, `list_id`, `plex_watchlist`, `trakt`, `address`, `list_test`, `list_sync` | A config item: a list kept elsewhere, whose films and shows become wanted. It only adds. Not a page's list, and not a feed. [lists.md](lists.md). |
| List preview | `Counts`, `Sorted`; UI `ListPreviewDialog` | `list_preview`, `known`, `away`, `barred`, `unidentified`, `wanted` | What a list would ask for, counted before it is saved. |
| Kept off lists | `Barred`, `bar` | `list_barred`, `barred` | A title a Radarr or Sonarr kept its lists from adding: no list asks for it, and a person can. Not Removed. |
| Source list | `SourceList`, `ListLeftOut`, `BringLists` | `lists`, `left_out`, `their_kind`, `reads`, `needs_key`, `radarr_lists`, `sonarr_lists` | A list Radarr or Sonarr adds from, as the list it becomes, or why it stays there. |
| Condition | `Condition`, `RuleFact`, `RuleMatch`, `TagFact` | `conditions`, `match`, `fact`, `test`, `values`, `tag_add_facts` | A test of what the source says of a title, of its lists or of its tags, in the form of an automation or a rule of names. Not a placement rule, and not a rule. |
| Automation | `Automation`, `AutomationId`, `Actions`, `Step`, `SHIPPED`, `LastRun`, `automation::fire` | `automation`, `actions`, `automation_list`, `automation_check`, `last_run`, `automation_failed` | A config item: one or more triggers, and a form or a script that says what to do at each. |
| Trigger | `Trigger` | `trigger`, `triggers`, `title.requested`, `title.identified`, `title.metadata_refreshed`, `title.matched`, `title.download_started`, `title.download_stalled`, `title.placed`, `title.enumerated`, `season.enumerated` | A step an automation runs at. `title.metadata_refreshed` is no event, and not the task `title.refresh`. |
| Webhook | `Webhook`, `WebhookId`, `WebhookBody`, `WebhookRequest`, `Action::WebhookSend`, `DueWebhook`, `Webhooks` | `webhook`, `webhook_`, `webhook_send`, `webhook.send`, `webhook_failed` | One signed request an automation sends to its URL. |
| Webhook key | `WebhookKey`, `PublicKey` | `webhook.signing_key`, `webhook_key_get`, `webhook_key_rotate`, `x-bb-sig`, `kid` | The ECDSA key every webhook is signed with, a secret, and the public half a receiver checks with. Not the signing key of sessions. |
| Test event | `Sample`, `SampleOutcome`, `samples` | `events`, `title_ids` | A made-up event an automation is tried on before a save. Nothing is done for real. |
| Enumerate | `ScheduleName::Enumerate`, `enumerate::enumerate`, `EnumerateSteps` | `enumerate` | The schedule that runs automations on every title and season in turn. Not a library scan: it reads no disk. |
| Cleanup mark | `cleanup::mark`, `Pending`, `CleanupState`, `Action::CleanupMark` | `cleanup`, `cleanup_mark`, `cleanup_list`, `marked_at`, `title.cleanup_marked`, `season.cleanup_marked` | What an automation sets on a film, a show or a season it finds no longer needed. It deletes nothing by itself. |
| Approval | `cleanup::approve`, `cleanup::approve_older`, `AutoApproveSettings` | `cleanup_approve`, `approved_at`, `approves_at`, `cleanup.auto_approve`, `title.cleanup_approved`, `season.cleanup_approved` | A person's or the timer's yes to a cleanup mark. |
| Cleaned up | `cleanup::Unit`, `cleanup::next`, `cleaned_up::Deletion`, `CleanupReason`, `NotDeleted`, `Nudge::Cleanup` | `cleanup.free_space_below`, `cleanup.delete_at_most`, `title.clean_up`, `season.clean_up`, `title.cleaned_up`, `season.cleaned_up`, `not_deleted` | What Bowerbird deleted because it was approved and room was needed: a film, or one season. |
| Keep | `cleanup::keep`, `SavePart::Keep` | `keep`, `seasons_kept`, `title.kept`, `season.kept` | A person's answer to a cleanup mark: it ends, the film, show or season is wanted again, and none marks it again. Not Locked, which is about better files. |
| Source automation | `SourceAutomation`, `RuleLeftOut`, `source_automation::rules` | `automations`, `left_out` | A rule Radarr or Sonarr gives its tags by, as an automation to bring in, or why it stays there. |
| Source name | `SourceName`, `SourceNameKind`, `NameLeftOut`, `source_name::names` | `names`, `without`, `other_ids`, `fixed`, `left_out` | A name setting of Radarr or Sonarr, as a name format to bring in, or why it stays there. |
| Alias | `Title::aliases`, `TitleMetadata::aliases` | `aliases` | Another name a title is known by, in Latin script. A release under any of them is the title's. |
| Language name | `LanguageName`, `Title::language_names`, `TitleMetadata::language_names`, `Title::names_counted`, `Languages::counts_name` | `language_names` | An alias or translation with the language its source gives it. `matching.refuse_names_in_other_languages` decides which of them count. |
| Qualifier | `title::split_qualifier`, `title::without_year`, `title::name_and_year`; UI `withoutYear`, `nameAndYear` | | The year or country in brackets that tells same-named titles apart ("Copper Street (US)"). A release may leave it out, but may not give another. |
| Part | `Part`, `PartId` | `part`, `part_id` | One thing to acquire: the film itself, or one episode. |
| Kind | `Kind` | `kind` | What sort of media a title is, `film` or `show`. It decides how names are parsed and files are named. |
| Season | `PartGroup`, `DatedPart`, `TitleSeason` | `season`, `seasons` | The season number on a show's part; `0` holds specials. `TitleSeason` is one in `title_read`. |
| Year season | `engine::by_year`, `bowerbird_profiles::parser::YEARS` | | A season numbered by its year (1900 or later), such as `S1933`. It is searched whole, even for one episode, since releases give no episode number. |
| Number | | `number`, `numbers` | A part's place within its season (the `05` of `S02E05`). |
| Part number | `PartNumber` | `{season, number}` | Where a part of a show sits, e.g. S01E04, before the part exists. |
| Scope | `Scope` | `scope` | Which parts of a title a want covers: a selection, `future` and `specials`. Parts outside it are `skipped`. |
| Selection | `Selection` | `selection` | The parts known now that a scope takes: `"all"`, or whole seasons and `seasonless` (parts in no season). Never single episodes. |
| Future | `Scope::future` | `future` | Whether parts announced later join a want's scope. The show page calls it "New episodes". |
| Specials | `Scope::specials` | `specials` | Whether season 0 joins `"all"` and `future`. |
| Announced | `Announced` | | When a part became known: `Before` (the selection decides), `Later` (future decides) or `First` (a show's first list of episodes, where either decides). |
| Held scope | `WantRecord::held_scope`, `want::held_scope`, `want::is_held_scope` | `held_scope` | A want's scope made from the seasons its title holds whole, not set by a person since. Setting a whole scope clears it; a widen keeps it. |
| Left out | `decide::LeftOut` (`ByHand`, `ByNobody`) | | A `skipped` part outside its want's scope: by nobody under a held scope, else by hand. A part left out by hand keeps a pack that holds it out of an upgrade. |
| Re-scope | `Rescoped`, `PartChange` | `title_update`, `title.scope_updated`, `unskipped`, `skipped` | Setting a want's scope: parts move between `skipped` and their real state. |
| Profile | `Profile`, `ProfileId` | `profile`, `profile_id`, `warnings` | Named quality preferences on a title: levels, best first, and a `tolerance`. [choosing.md](choosing.md). |
| Level | `Level`, `LevelResolution`, `Fit`, `Level::takes_largest` | `levels[]`, `level`, `largest` | One rung of a profile: a resolution and a range of rates, `min` and `max`, with an optional `target`. Counted from 0 in code, and from 1 where it is shown: Priority 1 on a page (design rule 71), `Level 1` in the API. A held file that takes none is below every level: Below on a page, `level` null in the API. |
| Remux only | `Level::remux_only`, `Quality::is_remux_or_disc` | `remux_only` | A level that takes only a release whose name says Remux or full disc. A held file meets it when its stored source is one of those. |
| On target | `Fit::on_target`, `CompiledProfile::off_target` | `on_target`, `off_target` | Within the profile's `tolerance` of its level's target. It decides when a want is done. |
| Wait for better | `ScoringSettings::wait_for_better`, `Engine::wait_for_better` | `scoring.wait_for_better` | How long Bowerbird collects before it chooses, counted from when the first better release a feed brought was published. A search chooses at once. |
| Choosing | `Job::choosing`, `Job::choose_at`, `job::Collected`, `WantDetail::choosing`, `Choosing`, `CollectedRelease`, `StepDetail::Choosing` | `choosing`, `choose_at`, `collected_release`, `collected`, `indexers`, `rate` | A job whose feed brought something better than what is held: it collects releases until `choose_at`, then picks one. Its stored step detail keeps the older name `collecting`. |
| Unsearched, Unchosen, Chosen | `decide::Holder`, `job::holders`, `job::unsearched_beside`, `job::take_from`, `StepDetail::TakenOver`, `JobTakenOver` | `step aside`, `taken_over` | How firmly a running job holds a part: its search has not run, it has not decided, or it has decided. |
| Running time | `Running`, `PartMetadata::running_minutes`, `Measured` | `running`, `running_minutes` | How long a part runs, or a held file's own length from its container. Sizes are measured per hour of it. |
| Tolerance | `Profile::tolerance` | `tolerance` | How far from the target still counts as On target, as a share of it. |
| Library | `Library`, `LibraryId` | `library` | The one catalog of everything Bowerbird holds, and its config item in `config/library.yaml`. |
| Library config | `LibraryConfig` | | The library as config holds it now, with the own folders no media path may overlap. Not the library's config item. |
| Locked | `Title::locked`, `want::set_locked_in`, `want::locked_chosen`, `want::kept_as_is_of_titles`, `want::is_kept_as_is` (a pick or Locked) | `locked`, `locked_chosen`; stored as `never_upgrade`, `never_upgrade_chosen` | A title that gets no upgrades. Only missing files are searched for. BEHAVIORS.md 2.10 is the definition. Stored under the older `never_upgrade` keys. |
| Media path | `MediaPath`, `MediaPathId`, `MediaPathTitles` | `media_paths`, `media_path_id` | A place on disk the library spans. The library lists them in order, and a title is under the one the media path choice gives it. |
| Download folder | `MediaPath::own_download_folder` | `download_folder`, `download_folder_list` | Where the downloads for one media path are saved, as Bowerbird sees it. Each media path must have one. |
| Loaded (media path) | `Absent`, `absent`, `Looks`, `NotLoaded`, `MediaPaths::absent`, `Located::absent` | `not_loaded`, `absent`, `files_absent` | A media path whose folder reads and holds one of its recorded files, or has none recorded. One not loaded is `Absent` in the code. |
| Placement rule | `PlacementRule` | `search_for`, `kind`, `tags` | A kind and tags a title must all have to match. A tracker's `search_for` is a list of them. Not a placement, and not a rule. |
| Default (media path) | `Library::default_for`, `Library::missing_defaults`, `MediaPathReason::Default`; UI `lastFor` | `default_for`, `default` | The last media path in the order that takes a kind. Pages say Any. Not the new want profile, which pages also call Default. |
| Media path choice | `media_path_choice::choose`, `MediaPathChoice`, `MediaPathReason`, `TitleMediaPaths`, `MediaPathOffer` | `title_explain_placement`, `matches`, `tags`, `reason`, `media_paths` | Which media path a title's files go to. [placement.md](placement.md). |
| By rules (trace) | `media_path_choice::by_rules`, `ByRules`, `PlacementStep`, `PlacementVerdict`, `Landing`, `LandsBy` | `by_rules`, `steps`, `verdict` (`takes`, `lacks`, `not_reached`), `default`, `lands` (`tag`, `kind`, `default`), `folder` | The media path choice for a new title, step by step: each media path that takes its kind in order, then the default. |
| Media file | `MediaFile`, `MediaFileId`, `Header` | `media_file`, `media_file_id`, `running_seconds`, `width`, `height`, `headers_read`, `tracks`, `color_stated`, `read_failed`, `hdr_unread`, `site_id`, `torrent_name` | A file in a media path that stores a part, with what its headers said when last read. |
| Recognized | `Recognized`, `RecognizedBy`, `media_file::recognize`, `HeldAs`, `same_file.rs`; `RECOGNIZED_BY` (UI) | `recognized`, `by`, `size`, `file_list` | The release an adopted file is, told by its exact length, or by what Radarr or Sonarr grabbed. Never what a job recorded. |
| File list | `FileLists`, `Engine::read_file_lists`, `Engine::file_list`, `torrent_files`, `JobRecord::listed` | `release_file_list`, `file list` (a step) | The paths and lengths of a release's files, from its torrent file, or from the client once a magnet completes. A release chosen over a file is judged again by it, and a season pack's decides its reading. [choosing.md](choosing.md). |
| Judged size | `MediaFile::judged_bytes` | `judged_bytes` | What a level measures a media file by: a placed file's share of its release's size, or an adopted file's own bytes. |
| Piece | `Piece` | `piece` | One file of a film stored in several (`cd1`, `cd2`). |
| Tracker | `Tracker`, `IndexerId` | `tracker`, `indexer_id`, `name` | One site as configured: its adapter, secrets, rate limit, seeding rule and any proxy. `enabled: false` switches it off. The older word stays in `indexer_id`, the warning kind `indexer_failing` and the metric names. |
| Hit and run threshold | `Tracker::hit_and_run_threshold`, `Adapter::hit_and_run_threshold`, `MustFinish`, `HitAndRuns` | `hit_and_run_threshold`, `hit_and_run` | The share of a whole torrent from which Bowerbird never cancels its download for a better release, since the site likely counts that a hit and run. |
| Title flag | `TitleFlag`, `TitleRecord::flags`, `want::flagged` | `flags`, `search_again` | A mark Bowerbird keeps on a title's parts for its own later work. The one flag is `search_again`. |
| Used for | `Tracker::used_for`, `IndexerProtocol::used_for`, `kinds_used_for` | `search_for`, `used_for` (an `adapter_list` entry) | The titles a tracker is searched for and chosen from, as placement rules. With none, every kind its adapter searches. |
| Tracker points | `Tracker::points`, `TrackerOrder`, `TrackerOrderOf`, `Provenance` (each side's tracker and number) | `film_points`, `show_points`, `tracker` (score part) | A tracker's number for films and its number for shows, signed, 0 unless set. It adds to the score of each release the tracker lists, and of each file it gave. |
| Passed over | `FeedReject::passed_over` | `passed_over` | A feed's release for a title its tracker is not used for. It is never judged, and is kept so Compare reads it as ruled out. |
| Site not used | `SiteNotUsed`, `SiteLeftOut`, `OtherSite` | `left_out`, `prowlarr_left_out`, `usenet`, `categories` | A site switched on in Prowlarr that cannot be a tracker here, and why. `prowlarr_test` gives it in `others`, beside those that Prowlarr alone can read. |
| Direct site | `DirectSite`, `NamedDirectSite`, `DirectOffer`, `directTracker`, `Site`, `read_by` | `direct`, `prowlarr_direct_site`, `here` | How a site is read without Prowlarr: its adapter, address and variables, and which keys Prowlarr gives. `read_by` says which tracker reads a site. Pages say Move to Bowerbird. [indexers.md](indexers.md#a-site-moves-off-prowlarr-by-an-edit-of-its-tracker). |
| Prowlarr connection | `ProwlarrSettings`, `Prowlarr`, `Refreshed` | `prowlarr` (the settings section, and a tracker's number there), `prowlarr_feed` (the name there of the feed a tracker reads without it), `prowlarr.url`, `prowlarr.api_key`, `prowlarr_test`, `prowlarr_sync`, `prowlarr_saved` | A person's own Prowlarr, whose sites are trackers here. `prowlarr_test` takes an unsaved `url`, `api_key` and `trackers` too, and gives the sites the next reading would add. Pages say site for what Prowlarr calls an indexer. [indexers.md](indexers.md#a-prowlarrs-sites-are-ordinary-trackers). |
| Indexer | `Indexers` | | The service inside Bowerbird that asks a tracker for releases and follows its feed. The word is never shown on a page. |
| Release | `Release` | `release` | One offering a tracker lists. It may hold several parts. |
| Rank | `Rank`, `Rank::collected`, `DecidedBy`, `ChosenWhy` | `decided_by`, `why` (`title.matched`) | How `decide` orders the releases it may take, best first: score, then size, revision and seeders. |
| Scoring | `Scoring`, `ScoringSettings`, `ScoringOf`, `Point`, `CompiledProfile::with_scoring` | `scoring`, `level`, `full_season`, `upscaled`, `recorded_from_tv`, `hdr`, `dolby_vision`, `hdr10_plus`, `on_target` | The signed number each row of a score adds, one scale for every profile. 0 turns a row off. |
| Score | `Score`, `ScorePart`, `CompiledProfile::score`, `Score::replaces` | `score` (`total`, `parts[]` of `point`, `language`, `points`), `next_score` | The plain sum of the points that apply to a release or a held file. |
| Upgrade threshold | `Scoring::upgrade_threshold` | `scoring.films_upgrade_threshold`, `scoring.shows_upgrade_threshold`, `min_increase` (a comparison's) | How much higher a release's score must be than the held file's to replace it. One number per kind. |
| Prefer HDR | `Level::prefer_hdr`, `Fit::hdr_preferred` | `prefer_hdr` | A level's option: HDR points count only at such a level. HDR is never required. |
| HDR base | `Hdr::facts` | `hdr10_plus` (points) | The layer that plays without Dolby Vision: HDR10, HDR10+ or HLG. |
| HDR from | `HdrFrom`, `Quality::hdr_from`, `Quality::as_file`, `Parser::parse_file` | `hdr_from` | Where a release's HDR was read: `name` (it says so) or `source` (a 2160p Blu-ray that does not mention HDR reads HDR10). A file's HDR comes from its headers instead. |
| Capture | `rank::capture` | `recorded_from_tv` (points) | A release recorded from TV (HDTV, PDTV, DSR, SDTV). An unknown source is not one. |
| Upscaled | `Quality::upscaled`, `Facts::upscaled` | `upscaled` (quality, points) | A release whose name says its picture was upscaled, or a held file that came from one. It keeps its level and scores `upscaled`. |
| Release id | `ReleaseId`, `ReleaseId::with_site_id` | `release_id` | A release's stable id, a hash of its tracker's id, its name and its site id. |
| Download | | `download`, `release_name` (`download_list`) | A release handed to a download client. Pages name it by its release's name; `name` is the client's. |
| Job | `Job`, `JobId`, `JobSummary`, `Placed` | `job`, `job_id`, `job_part` | One attempt to get parts through the stages. `JobSummary` is what `job_list` serves. |
| Task | `Task`, `TaskId`, `TaskChange`, `AddedChange` (`task_add`'s, no bulk kind but `title.search`), `TaskState`, `TaskAdded`, `TaskHandler` (bulk: `MediaPathScanTask`, `TitleLookupTask`, `TitleRefreshTask`, `TitleSearchTask`, `TitlePreviewTask`), `Engine::add_tasks`, `Engine::queuing`, `Engine::run_tasks`; UI `TaskBar` | `task`, `task_id`, `task_add`, `task_list`, `task_cancel`, `task_run`, `kind`, `last_alive_at`, `not_before`, `run_now`, `background`, `without_background`, `queued`, `running`, `done`, `failed`, `canceled`, `run`, `task_counts`, `task_title_counts`, `titles` (`task_list`), `searching`, `plan` and `searches` (`task_add`) | One change to one title from a queued list, or bulk work Bowerbird queues. Not a job. [tasks.md](tasks.md). |
| Offered | `JobRow::fed` | `job.offered`, `job.found_by` | Releases a job judges instead of searching: a feed's, or those another job found (`found_by`). |
| From feed | `JobRecord::from_feed`, `JobRow::unsearched` | `job.from_feed` | Releases a feed brought a job that has still to search. The job judges them with what its search finds. |
| Fold | `Job::searches` | `searches` | A failed job that chose nothing takes the place of the same failed job before it. `searches` counts them. |
| Searched at | `WantDetail::searched_at`, `want::set_searched` | `part.searched_at`, `searched_at` | When a job last asked the trackers for a part, or took a feed's releases for it. |
| Last attempt | `Attempt`, `AttemptOutcome`, `WantDetail::last_attempt` | `last_attempt`, `outcome`, `shadowed`, `none_fit`, `nothing_found_yet`, `canceled`, `several`, `refused`, `unanswered` | A want's last search, or its match attempt while unmatched, with what came of it in one word. |
| Job outcome | `JobOutcome`, `Missed::outcome`, `want::ended_outcome` | `outcome`, `nothing_found`, `none_fit`, `canceled`, `failed` | What a failed job came to. Not the job state `canceled`. |
| Search at | `WantDetail::search_at`, `want::SearchAtOf`, `Engine::search_starts` | `search_at` | When the next search for one of a want's parts should start, foreseen from the worker's queues. |
| Step | | `step` | One plugin invocation within a stage. |
| Step result | `StepResult`, `StepResultId` | `step_result` | The recorded outcome and reason of one step. |
| Comparison | `Comparison`, `ComparisonReason`, `Facts`, `Fact`, `HdrSeen`, `Target`, `words::comparison_line`, `words::fact_cell`; `comparisonWords`, `reasonWords`, `factCell`, `differenceCell`, `litFact`, `Comparisons`, `FactTable` (`ui/src/comparison.tsx`) | `compared`, `reason`, `better`, `decided`, `held`, `release`, `held.target`, `release.target`, `over_max`, `parts`, `bytes_per_hour_up_to`, `incomplete`, `min_increase` | A release held against a file it would replace: both sides' facts and the one `ComparisonReason` that decided. |
| File comparison | `FileComparison`, `FileFacts`, `FileFact`, `StepDetail::FileCompared`; `FileCompared` (`ui/src/comparison.tsx`) | `compared`, `file_compared`, `decided`, `held`, `new`, `running_seconds`, `audio`, `resolution`, `bytes_per_hour` | A video refused after download held against the file it would replace, both read from their headers. |
| Step detail | `StepDetail`, `DiskFault`, `RuledOut`, `DecidedBy`, `JobRefusal` | `detail`, `searched`, `judged`, `chosen`, `collecting`, `missed`, `needs_help`, `file_compared`, `not_placed`, `ruled_out`, `ruled_out_words`, `decided_by`, `refusals`, `running_assumed`, `largest`, `canceled`, `category` | The typed facts of a search or decide step result, or of a person's cancel. |
| Missed | `Missed`, `MissCause`, `BestMissed`, `WantDetail::missed` | `missed`, `asked`, `causes`, `best`, `lacked`, `held`, `unsearched`, `unsure`, `lead`, `terms`, `outcome` | What a `decide` that took nothing saw, and why, with its job outcome. |
| Best seen | `BestSeen`, `WantDetail::best_seen`, `want::with_best_seen` | `best_seen`, `why`, `indexers` | With nothing held, the closest release of a film's last missed, or of each season's, with the trackers that offered it. |

## Kinds

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Film | `Kind::Film` | `film` | A title that is one part. |
| Numbering tag | `Numbering::tag`, `Tag::is_numbering` | `daily`, `anime` | A tag that sets a show's numbering: `daily` by air date, `anime` by absolute number too. It does nothing on a film. |
| Numbering | `Numbering`, `Title::numbering` | | How a show's parts are searched and matched, from its tags: by air date, by absolute number, or by season and number. |
| Show | `Kind::Show`, `Kind::is_show` | `show` | A title whose parts are episodes. Never `series`. |
| Episode | | `episode` | Prose for a part of a show. |

## Want lifecycle

A title has at most one want, kept for the title's whole life: never deleted, never replaced. Done and Canceled are not stored as a state; they are read from the want (`WantState::of`).

| Step | Meaning |
|---|---|
| Ask | `title_create`, event `title.requested`: the first ask for a title makes its want. |
| Widen | `want::widen`, `Scope::widened`: asking again makes the want's scope the union of the old and the asked, and reopens it. `title_set_pick` answers the episodes a pick added as `widened`. |
| Matched | `Want::matched`: a metadata source confirmed the title and added its parts. A title with no id is never matched. |
| Needs a match | `Title::needs_pick`: several of the source's titles fit, or only a near match its files contradict. A person settles it by naming an id. |
| Near match | `Pick::Near`: the only result that agrees with a title's name, and only by a dropped suffix, an alias or a year off. |
| Namesakes | `Title::namesakes`, `Namesakes`: a title's place among those with the same kind, name and year. Any but the first gets its id in its folder's name. |
| Same-named | `want::same_named`, `Candidate::same_named`, the rule `same_named`: other titles of the same kind that share a release name, whatever their year. A release that fits both is taken for neither, unless a person picks it. |
| Progress | `WantProgress`, `PartActivity`: a want's parts in scope by state, counted when read. |
| State | `WantState`: the one word a want reads as; see [want states](#want-states). |
| New want profile | `UserRecord.new_want_profile_id`, `bowerbird_auth::new_want_profile`, `Nudge::NewWantProfile`: a user's profile for a new want, the last one `new_want_profile_set` named. Pages call it Default; its row on the tuner is `profiles.default`. |
| Fulfilled | `WantProgress::done`, `done_want!`, `want::is_done`, `want::available_done`, `want::refreshed_shows`, `Wanted.done`, `WantRecord.done_at`, event `title.completed`: the scope is closed and every part that counts is held, whatever its quality. Such a want reads `available`, or `off_target` while a held file is off its level's target. A state, not a deletion. |
| Cancel | `title_cancel`, event `title.request_canceled`: the scope becomes empty (`Scope::nothing`) and the want reads Canceled. The old scope is kept (`WantRecord::canceled_scope`), so Ask again (`WantDetail::ask_again`) can set it back. |
| Open | `open_want!`, `want::is_open`: neither done nor canceled. This is what the metrics, retention, the match loop and the Wants page's Open tab read. |

## Matching

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Match | `bowerbird_metadata::find`, `find_for_adopted`, `want::match_adopted`, `want::rematch` | `match_ids` (`title_update`), `title_refresh`, `title.identified` | A metadata source filling in a title and adding its parts, or a person moving a title to another entry. Not the matcher. |
| First lookup | `TitleLookupTask`, `want::ToLookUp`, `Engine::queue_lookups` | `title.lookup`, `match_at` | The task that matches a title not matched yet: one per title until it is matched or needs a pick. |
| Lookup | `MetadataSource::lookup` | `metadata_lookup` | Fetching one title with its parts from the source by id, storing nothing. |
| Slug | `MetadataSource::tvdb_id_by_slug` | | TheTVDB's name for a show in its site links (`thetvdb.com/series/<slug>`). One call turns it into an id, and no title stores it. |
| Known | `Known`, `want::KnownTitle` | `known` | A search candidate that is already a title. |
| Local search | crate `bowerbird-metadata`, module `local` | `metadata_search` with `local: true` | What Bowerbird already knows by a name, without asking the source. |
| Searched cache | Memory cache `searched_titles` | | The source's search answers, kept for local search. |
| Folder id | `bowerbird_library::folder_id` | | An id in a folder's name, as `[tmdbid-1]`. It names the title outright. |
| Match attempt | `MatchAttempt`, `MatchAttemptRecord::not_found_in_row`, `NoMatch::refused`, `warning::NO_MATCH_AFTER` | `match_attempt`, `match_attempt_list`, `not_found`, `refused_until`, `ids_tried`, `no_match`, `match_refused` | The last failed try to match a title, with the candidates to pick from. |
| Refresh | `want::refresh_title`, `Event::TitleMetadataRefreshed` | `title_refresh`, `refreshing`, `title.metadata_refreshed` | Asking the source again for a matched title. |
| Merge | `want::merge_holders`, `want::match_adopted`, `want::settle_moved` | `merged` (a `title.match_updated`) | A match or refresh moving one title's parts and files onto another with the same id. [matching.md](matching.md). |

## Want states

Rust `WantState`, field `state` of a want, and `want_state` on a title and on a search result. It is read, never stored: the first state below that holds, except that Canceled is tried first. The Wants page sorts by this order (`WantState::rank`), and a show reads as its most urgent part.

- `title_list_wanted` leaves out `available`, `off_target` and `canceled` unless its `states` names them.
- A held title whose want is canceled reads what it holds instead (`WantState::of_title`).
- Pages show both `available` and `off_target` as In library.
- No tracker, Not loaded, Read-only and No place are served but never logged. Events keep the stored word ([wants.md](wants.md)).
- While a job runs, a part shows its stage's word.

| State | snake_case | When |
|---|---|---|
| Needs a match | `needs_pick` | Several entries fit, or only a near match its files contradict. A person picks. |
| Not merged | `not_merged` | Not matched, and its match was kept apart from another title, so a person decides (`WantFacts::not_merged`). |
| Looking up | `not_matched` | No metadata source has confirmed it yet. Once a look-up ended, `look_up` gives its outcome, which shows in its place. Never worded Not matched, which is too close to No match. |
| Error | `error` | The client stopped a part's download, or a held file's upgrade, on its own error. Read before Client down. |
| Client down | `client_down` | A part or an upgrade is queued or downloading while the `client_unavailable` warning is open, in any client state but `error`. |
| No tracker | `no_tracker` | It has something to search, and no tracker is on and used for it. |
| Not loaded | `not_loaded` | It has something to search or a complete download to place, and its media path is not loaded. |
| Read-only | `read_only` | It has something to search and its media path is read-only. |
| No place | `no_place` | It has something to search or a complete download to place, and no media path takes it. |
| Stalled | `stalled` | A download of a part or an upgrade is stuck, stalled. |
| Not started | `not_started` | A download of a part or an upgrade is stuck, not started. |
| Paused | `paused` | A download of a part or an upgrade is paused in the client. |
| Downloading | `downloading` | A part or an upgrade is downloading. |
| Queued | `queued` | No part is downloading, and a release is taken but not downloading yet. |
| Moving… | `processing` | A part or an upgrade is processing, or its download is complete. |
| Choosing | `choosing` | A job is choosing for a part. |
| Searching | `searching` | A part is searching. |
| Missing | `missing` | A part is missing. |
| Not out yet | `unreleased` | Everything out is held, and a part is not out yet or the show lists no episode yet. |
| Ongoing | `may_return` | Everything is held, and the scope is not closed. |
| In library | `off_target` | Fulfilled, and a held file that counts is off its level's target (`WantProgress::off_target`, `Judged::OffTarget`). Still searched for. Called Off target where the two must be told apart. |
| In library | `available` | Fulfilled, and no held file is off target. A running upgrade shows its own word, and the want stays done (`WantState::done`). |
| Canceled | `canceled` | The scope is empty. |

Words the states rest on:

- **Closed** (`Scope::closed`, `want::season_closed`): nothing more can come into a scope. A season is closed once the show has ended or, except for season 0, once a later season is listed.
- **Asked** (`PartRecord::asked`, `want::asked`, `want::rematch`): a missing part someone just asked for, or whose title's match changed, that no search has started for since. The worker searches it at once. Not `Missed::asked`, a count of trackers.
- **Dropped** (`PartRecord::dropped`): a numbered part the source no longer lists. It counts toward done only with a file, and no search takes it.
- **Something to search**: a part choosing, searching or missing, or a held file that is off target or, while the want is not fulfilled, wants better.
- **Good enough** (`Judged`, `want::JudgedOf`): a held file at the profile's top level, and on its target where it has one. Otherwise it wants better (`wants_better`, `Looking`). Wanting better does not keep a want open.
- **Wants better reason** (`WantsBetterReason`, `WantProgress::wants_better_reason`, `Judged::reason`, `want::wanting_better_titles`): why a held file is not good enough, `below_top_level`, else `off_target`. Older events also hold `language_standing`. None means Bowerbird looks for nothing better.

## Part states

Rust `PartState`, column `state`.

| State | Meaning |
|---|---|
| `unreleased` | Not out yet. |
| `missing` | Out, wanted, no file. While a running job holds its download it is served `downloading` (`PartActivity::new`). |
| `searching` | Asking the trackers. |
| `downloading` | Release grabbed, in the download client. |
| `processing` | Unpack, verify, match, place. |
| `available` | In the library. |
| `skipped` | Outside the want's scope, or its file is gone. The library reads one with a live file as `available` (`want::held_state`). |

**Out** (`part::is_out`, `out_date`, `released`): a part is out once releases of it can exist (BEHAVIORS.md 6.1). A title is out once every part is and, for a show, the show has ended.
A want's `released` is the nearest out day of its parts in scope; its `out_date` looks only at those not out yet.

## Job states

Rust `JobState`, column `state`.

| State | Meaning |
|---|---|
| `running` | Not done; the worker picks it up, also after a restart. |
| `succeeded` | Every part it holds that is still wanted is in the library. |
| `failed` | Ended without some of its parts. The last step result says why, and its job outcome what it came to. |
| `canceled` | Stopped between steps: nothing it holds is wanted any more, or another job took it all. |

**Job words** are `jobWord`, and **download words** `downloadState` (`ui/src/words.ts`, `states.ts`). A release a job gave up on reads Refused on every page, never "given up" or "failed".

**Disk faults** are `DiskFault`: why a file could not be put in place.

**Miss reasons** are `RuledOut` (`missed.rs`): why a search took nothing, in the same words on every page and in `title_read`. A last match with no candidates reads No match, never Not found, which is a media file a scan could not find.

## Stages

Rust `Stage`, column `stage`. Search to `place` always run in this order.

| Stage | snake_case | Meaning |
|---|---|---|
| Search | `search` | Ask trackers for releases. |
| Decide | `decide` | Parse releases, run the rule chain, rank and choose. |
| Fetch | `fetch` | Hand the chosen release to the download client. |
| Process | `process` | Run the processor, if one applies, over the finished download. |
| Place | `place` | Match files to parts, verify them, and put them in the library. |
| Move | `move` | The stage of a Move to job stored by an older build. A move is tasks now. |

## Engine

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Engine | `Engine`, `EngineSettings`, `ScheduleSettings` | `engine` | Walks jobs through the stages. Its worker runs inside `serve`. Crate `bowerbird-engine`. |
| Worker round | `Engine::round_at`, `Engine::pace`, `pacing` (`Pacer`, `Backoff`) | `bowerbird_worker_rounds_total` | One pass of the worker's jobs loop, every 30 s or when an operation wakes it. Its timing is "pace", never "schedule". |
| File work | `FileWork` | | One job's `process` and `place`, run apart from the worker round, one job at a time. |
| Plugins | `Plugins` | | The plugins jobs run over, chosen once in `main.rs`. |
| Mode: active, shadow | `bowerbird_core::Mode`, `Mode::is_shadow`, `ServerSettings::mode` | `server.mode`, `active`, `shadow`, `mode` (`system_info`) | The run mode, read once at start. Active downloads what it chooses; shadow chooses and records, and adds nothing. Not `CollectMode`. |
| Stuck: not started, stalled | `Stuck`, `StuckKind`, `stall::Limits`, `DownloadClient::why_stuck` | `stuck`, `not_started`, `stalled`, `since`, `reason` | A running download with no byte yet, or no new one for a while, or too few for `downloads.stuck_after`. Only time the client calls downloading counts. `reason` is the client's own why. |
| Give up a stuck download | `Engine::give_up_stuck`, `Slow`, `stall::Pace`, `DownloadSettings::stuck_after`, `least_daily_progress` | `stuck_downloads`, `downloads.stuck_after`, `downloads.least_daily_progress`, `slow` | Canceling a download that gained too little for `downloads.stuck_after`, and leaving its release blocked. |
| Alternatives | `JobRecord::alternatives`, `Alternatives`, `JudgedAlternatives` | `alternatives` | The other fitting releases a job knows once it has chosen. They are looked at first when its profile rules its download out. |
| Seeding | `job::Seeding` (`job::Hold::Own`) | `job.seeding_since`, `job.placed` | A download whose files are placed, kept to seed until its tracker's seeding rule removes it. |
| Seeding rule | `SeedingRule`, `Tracker::seeding_rule` | `remove_seeded` | Whether a tracker's downloads are unmanaged or managed, with the conditions. A tracker that states none is unmanaged. |
| Unmanaged | `SeedingRule::UNMANAGED` | `enabled: false` | Bowerbird never removes a complete download of this tracker. The client's own limits apply. Pages say Left to the client. |
| Managed | `SeedingRule::enabled`, `RemoveWhen` (`remove_when`) | `enabled: true`, `ratio`, `seed_time`, `remove_when` (`any`, `all`) | Bowerbird removes a complete download once its conditions are met: the first of them (`any`) or all (`all`). |
| Seed time | `SeedingRule::seed_time` | `seed_time` | How long a download seeds before Managed removes it. |
| Put off | `JobRecord::put_off`, `Transition::put_off`, `job::OtherTitleHolds`, `DownloadHolder::placed_as` | `job.put_off` | A release that waits at `fetch` because another title's job already runs its download. |
| No room | `JobRecord::no_room`, `Transition::no_room`, `SeedingOut::no_room`, `Processed::NoRoom`, `Claims`, `Engine::room_for`, `Engine::follow_room` | `job.no_room` | A release that waits at `fetch` because its media path has too little free space. |
| Profile check | `ProfileCheck`, `job::ask_profile_check`, `job::profile_checked`, `Engine::ruled_out_by_edit`, `SaveNote::ruled_out` | `job.profile_check`, `ruled_out` (`settings_save`'s written profile) | Whether a running download is to be judged again under its title's profile. |
| Found missing | `PartRecord::found_missing_at`, `want::found_missing` | `part.found_missing_at` | When an import or a scan found the part missing. Pacing reads it as searched then. |
| Seeding out | `SeedingOut`, `job::Seeding` (`job::Hold::SeedingOut`) | `job.seeding_out`, `title_list_refusals.seeding` | A complete download that was refused, canceled or left by a failed job, with nothing placed from it. It stays in the client as long as its tracker's seeding rule says. |
| Cross-seed | `CrossSeed`, `CrossSeedCandidate`, `SeedingOut::cross_seed`, `Plugins::cross_seeding` | `tracker.cross_seeding.enabled`, `job.cross_seeds`, `checking` (`download_list`), step `cross-seed` | A download added over the files of another, from a second tracker that has the same release. Nothing is downloaded. |
| Partial cross-seed | `partial`, `CrossSeedMatch::Partial`, `SeedFolder`, `SeedingOut::to_fetch` | `tracker.cross_seeding.match`, `security.max_partial_download`, `security.max_partial_piece_size`, `job.seed_folders` | A Cross-seed with the same video and other small files, which the client downloads. |
| Step outcome | `StepOutcome` | `outcome` | `ok`, `accepted`, `rejected` or `failed`. |
| Refusal | `Refusal`, `RefusalId` | `refusal`, `refusal_ids`, `title_list_refusals`, `title_clear_refusals`, `title.refusal_cleared`, `keep`, `refusals` (`WantDetail`: one per release name, of its missing parts), `forgotten` (`JobRefusal`: no refusal of its job names the release now) | A release refused for a part, with the reason. Not a rule's reject. |
| Refusal cause | `RefusalCause`, `Refusal::cause`, `overruled_by_pick` | `cause` | Why a release was refused, in one word of `RefusalCause`. It decides whether a pick may still take the release. |
| Blocked | `Refusal::blocked_by`, `Refused::blocked`, `pick::blocked` | `blocked_by`, `Blocked` (`title_list_releases`'s `ruled_out`) | A refusal made because this release's download was canceled, by a person or as stuck, or another was picked over it. Decide never takes it again for any part of the title, but a pick may. |
| Cancel a download | `JobRecord::cancel`, `job::DownloadCancel` (the stored ask), `TitleCancelDownload`, `job::ask_cancel`, `Engine::cancel_download` | `title_cancel_download`, `cancel` | A person's ask to stop a running job's download. Not `title_cancel`; the want stays open. |
| Best | `RELEASE_CHOICE_LABEL.best`, `want::PickAnswer::BestRelease`, UI `addedWith` | `picked: false` (`title_create`) | The add dialog's first answer to Release: `decide` chooses. Also used when nothing listed can be picked. |
| Choose | `pick.rs`, `Engine::pick`, `PartRecord::picked`, `Job::picked` (stored `JobRecord::picked`), `TitleListReleasesOutput` | `title_list_releases`, `release_name` (`title_create`, `title_set_pick`), `picked` (`WantDetail`), `job.picked`, `held` (`ListedRelease`), `reason` (`ListedRelease`) | A person takes one release from `title_list_releases`, overruling the profile and the rules ([which](choosing.md#what-a-pick-overrules)). |
| Pick lists | Memory cache `pick::PickLists`, `KEPT_FOR`, `pick::Open`, nudge `ReleaseList` | `title_list_releases`'s `progress` and `asking`; nudge `release_list` | `title_list_releases`'s answers, kept half an hour so that a pick needs no second search, and the lists whose trackers are still asked. |
| Tuner search | `TunerSearch`, `TunerSearching`, `SearchFailed`, `Engine::start_tuner_search`, `Engine::tuner_search`, `Engine::tuner_answers`, nudge `TunerSearch` | `release_rank`'s `search`, `searching` and `search_failed`; nudge `tuner_search` | A search a tuner card asks for. It makes no job and takes nothing. Not a task. |
| Last search | `last_search.rs`, `LastSearch`, `FRESH_FOR`; table `last_search_result` | `release_rank`'s `searched_at`; `replacements[].searched_at` | What each tracker last answered for a film, season or episode. [searching.md](searching.md). |
| Library search | `library_search.rs`, `TitlePreviewTask`, `LibrarySearchLine`, `LibrarySearch` (UI); tables `library_search`, `library_search_title` | `library_search`, `library_search_get`, task kind `title.preview`, `/settings/tuner/search` | The search of every title a tuning save judges anew, one task per title, started by a person. It downloads nothing until Apply. Not Preview, the dialog before the save. |

## Placement

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Placement | `Placement` | `placement` | One file put at a destination in one step, by the first placement method that works. Not a placement rule. |
| Placement method | `PlacementMethod` | `method` | What the placer calls to put a file there: `block_share`, `reflink`, `hardlink`, `copy`, or `move` (only from an unpack folder). |
| Placed as | `PlacedAs` | `placed_as` | What a placed file is on disk, in the same words everywhere: hard link, shared, copy, or move. |
| Probe | `StorageProbe`, `Placer::probe`, `MediaPathProbe` | `media_path_storage`, `read_only` | Placing a small file once by each method in a media path, to learn whether it can be written. |
| Copy check | `Placer::check_copy`, `Engine::check_copies`, `CopyChecks`, `Nudge::CopyCheck`, `WarningKind::FilesCopied` | `copies`, `files_copied` | Placing a 1 MiB file from a media path's download folder into it, to learn whether files there are hard links, share blocks or are copies. |
| Folder check | `Engine::check_folder`, `FolderCheck`; UI `folderAsked`, `downloadsAsked`, `FOLDER_REASON` | `media_path_check`, `folder`, `overlaps` | A probe of a typed folder before it is a media path, recorded nowhere. |
| Folder list | `FolderList`, `FolderListOutput`; UI `BrowseFolder` | `folder_list` | The names of the folders in one folder on the server, and with `files` of its files, to pick one with Browse. |
| Guard | `bowerbird_library::guard`, `Guard`, `Clearance`, `Overwrite` | `guard` | The one way a file under a media path is deleted or placed. [file-safety.md](file-safety.md). |
| Own folders, overlap | `OwnFolders`, `Overlap` | `overlap` | Bowerbird's own folders, which no media path may hold or lie in. |
| Save path overlap | `save_path_overlaps`, `WarningKind::SavePathOverlap` | `save_path_overlap` | A media path that holds a download folder, or lies inside it. `settings_save` refuses to make one, and one already there raises a warning. |
| Placing file | `DestinationPath::placing_path`, `is_placing_name`, `bowerbird_engine` module `placing` | `placing` | The hidden `.<name>.bowerbird-<job id>` a placement writes before the file gets its final name. |
| In flight | table `in_flight`, `in_flight::record`, `in_flight::forget` | | The destinations a job or move task is placing at, recorded before anything is written there. A scan leaves them alone, after a restart too. |
| Fallback | `Fallback` | `fell_back` | A placement method skipped because the filesystem could not do it. |
| Placed | `Placed` | | What a placement reports: its method, what it was placed as, its bytes and fallbacks. |
| Source path, destination path | `SourcePath`, `DestinationPath` | `source`, `destination` | A placement's two files. Not the video source. |

## Library

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Naming | `naming::placed_path`, `NamingSettings` | `naming` | Where a placed file goes under its media path, by the formats a person sets. [naming.md](naming.md). |
| Name format | `NameKind`, `NameValue`, `NameFault`, `name_format::written` | `film_folder`, `film_file`, `show_folder`, `season_folder`, `specials_folder`, `episode_file` | A folder's or file's name as text with values in braces: `{title} ({year})`. |
| Name rule | `NameRule`, `NamingSettings::file_format` | `naming.rules` | The name format for the files of the films or shows whose tags match. The first that matches counts. |
| Library path | `LibraryPath` | `path` | A path in the library, relative to its media path. |
| Live, replaced (retire) | `media_file::live`, `media_file::retiring`, `media_file::replace`, `media_file::replace_in_place`, `ReplacedFile` | `replaced_by`, `replaced`, `replaced_files` | A media file is live until an upgrade replaces it or a scan marks it gone. A replaced file's row stays until a new file of the same part is recorded at its path. |
| Gone | `media_file::mark_gone` | `gone`, `gone_at`, `confirm_gone`, `refused` | A media file a scan found missing and could not find anywhere else. When every one is missing, the scan asks (`confirm_gone`). |
| Not found (media file) | `MediaFile::not_found`, `media_file::set_not_found` | `not_found` | A media file a refused scan did not find at its path, until a scan finds it or marks it gone. Not the metadata source's `not_found`, which reads No match, nor the page an unknown id gives. |
| Moved (media file) | `media_file::follow` | `moved` | A media file a scan found at another path, by its size and header. Its record moves with it. |
| Adopt | `Adopted`, `media_file::adopt_kept`, `want::AdoptKeptOf` | `adopted`, `library_adopt`, `title.file_matched` | Recording a file already in a media path as a media file. |
| Adopted by hand | `MediaFile::by_hand`, `media_file::record_by_hand` | `by_hand` | A media file a person matched to its film or episode with `library_adopt`. An import does not move it. |
| Ignored | `Ignored` | `library_ignore`, `library.ignored`, `library.unignored`, `undo`, `ignored` | A path a person said is not media. Dismiss on the Import tab sets it. No scan lists it again until an agent takes it back. |
| Library scan | `LibraryScan`, `MediaPathScan`, `LibraryScanStarted`, `Scanning`, `ScanProgress`, `Nudge::Scan`, `Nudge::ScanProgress` | `library_scan`, `media_path.scanned`, `moved`, `scanning` (`media_path_list`), `progress` (`media_path_list`), `scan` and `scan_progress` (nudges) | Walking the media paths: follow what moved, adopt what is new, mark what is gone. Each media path's scan is a `media_path.scan` task. |
| Clues | `Clues`, `recognize` | | What a film's file says about itself beyond its name: container tags or an `.nfo`. |
| Season folder | | `season_folder` | A show folder's subfolder holding one season. |
| Files' name | `FilesName`, `files_name`, `find_adopted` | | The name and year a title's video files give. It is tried when the title's own name finds nothing, or only a near match. |
| File numbering | `FileNumbering` | | Which part of a show a file names: a part number, an air date or an absolute number. |
| Scan refusal | `ScanRefusal`, `ScanRefusalCause` | `refused`, `scan_refused`, `none_found`, `missing`, `unreadable`, `overlap`, `failed` | Why a scan changed nothing in a media path beyond marking files not found. `none_found` carries how many files are recorded. Not a refusal. |
| Unmatchable | `Unmatchable`, `Unmatched`, `MediaPathUnmatched` | `unmatched`, `reason`, `library_unmatched`, `under`, `waiting` | Why a scan left a file alone. |
| Unscanned | `Unmatchable::Unscanned` | `unscanned` | A film or episode the last scan passed because it was Ignored. The next scan takes it in or lists it. Not Not scanned, a media path no scan has walked. |
| Import tab | `ImportScreen`, `useUnmatched` | `/?unmatched` | The library's last tab: one list of what is on disk with no title, then the titles that need a match. Shown only when it has something. Not an import from Radarr or Sonarr. |
| Not imported | `Unmatchable::NotImported`, `FoundOnDisk`, `StoredFound`, `SeasonOnDisk` | `not_imported`, `found` | A film's file or a show's folder a scan recognized that no title has. A person imports or dismisses it. |
| Fit | `Fit`, `Sure`, `pick::fit` | `fit`, `sure`, `yes`, `no`, `several`, `none` | Whether a search's results name the one title asked for: only a single result with that name and year is sure. |
| Complete, Incomplete (title) | `PartCounts::complete`, `TitleFilter::complete` | `complete` | A title holding every part its card's bar shows, or fewer. A library filter, never stored. Not Incomplete, a file that is not whole. |

## Plugin points

| Term | Rust trait | snake_case | Meaning |
|---|---|---|---|
| Metadata source | `MetadataSource`, `MetadataSourceName`, `Sources`, `Routing`, `Watched`, `FilmSource`, `ShowSource`, `MetadataSettings`, `MetadataClient`, `SourceKey`, `METADATA_SOURCE_LABEL`, `sourceWords` | `metadata_source`, `metadata.films`, `metadata.shows`, `films_source`, `shows_source` (`system_info`) | Where a title's parts and dates come from. [metadata.md](metadata.md). |
| TMDB | `Tmdb`, `TmdbSettings` | `tmdb` | The Movie Database, for films and shows. Asked directly it needs `tmdb.api_key`. Crate `bowerbird_metadata::tmdb`. |
| TheTVDB | `Tvdb`, `TvdbSettings` | `tvdb`, `tvdb.api_key`, `tvdb.pin` | TheTVDB's own API, for shows, read with your key, and a PIN if the key is a subscriber's. Crate `bowerbird_metadata::tvdb`. |
| Episode order | `EpisodeOrder`, `EpisodeOrderName`, `OrderedEpisode` | `orders`, `dvd`, `absolute`, `alternate`, `regional`, `alternate_dvd`, `alternate_two` | Another way TheTVDB numbers a show's episodes besides the aired one, which numbers its parts. `title_read` serves them. |
| Episode id | `Part::tvdb_id`, `PartMetadata::tvdb_id` | `tvdb_id` (on a part) | TheTVDB's id of one episode. It joins a part to its place in each episode order. |
| Reading | `reading::Reading`, `reading::Orders`, `reading::Read`, `reading::Named`, `reading::Evidence`, `reading::PackReading`, `reading::PackRead` | | What one episode order makes of a release name's season and number: a part, or an episode no part is. The aired reading stands unless evidence rules it out. [choosing.md](choosing.md). |
| Unsure | `RuledOut::Unsure`, `Read::Unsure`, `PackRead::Unsure`, `RefusalCause::Unsure`, `Refusal::unsure`, `Missed::unsure`, `want::unsure` | `unsure` | A release whose readings differ, with nothing to settle them. It is not taken, but a person may pick it. Not a warning. |
| Relay | `Relay`, `bowerbird_relay::Handler` (the server), `MetadataSettings`, `PROJECT_RELAY`, `Through`, `RelayAbout`, `RateLimitKey::Relay`, `RelayRefusal` | `relay`, `metadata.relay_url`, `relay_about` | A server run by the project that caches TMDB's and TheTVDB's answers, so an install needs no keys. `metadata.relay_url` may name another. A relay refusal, the relay turning a call down itself, is not a refusal. [relay.md](relay.md). |
| Relay format | `relay::encode`, `relay::decode`, `relay::encode_search`, `relay::decode_search`, `relay::FILM_PATHS`, `relay::SHOW_PATHS`, `relay::TMDB_SHOW_PATHS`, `relay::spelled`, `RelayFormat`, `Through::format` | `/search/film`, `/film/tmdb/`, `/show/tvdb/`, `/tmdb-show/tmdb/` | The relay's own answer: one gzip JSON per search, film or show, whichever source it came from. A relay answers in no other. |
| Relay config | `RelayConfig`, `bowerbird_relay::config::Startup`, `StartupError`, `RelayAddress`, `ServedUpstream`, `PathRule`, `Pace`, `RELAY_RATE_LIMIT` | `/about`, `pace`, `paths`, `min_version`, `keep_secs` | What a relay serves at `/about`: its sources and credits, its paths, the pace to keep, and the lowest Bowerbird version it serves. Not a config. `Startup` is the relay's own TOML file. |
| Too old | `WarningKind::RelayTooOld`, `RelayAddress::too_old` | `relay_too_old`, `client_too_old` | A relay refusing this Bowerbird's version. The relay is not asked until that changes. |
| Relay store | `bowerbird_relay::store::Store`, `FileStore`, `ObjectStore`, `Answers` (`deploy/relay/worker/answers.ts`) | `store_url`, `cache_dir` | Where a relay keeps its answers until they end: the Durable Object's SQLite for the hosted relay, files for any other. [relay.md](relay.md#what-it-keeps). |
| Feed run | `bowerbird_relay::Handler::run`, `round` (`deploy/relay/worker/rounds.ts`) | `feeds` (in `/about`), `/run` | A relay's hourly reading of what changed at TMDB and TheTVDB, which deletes the stored answers of those titles. |
| Edge copy | | `cache.enabled` (`deploy/relay/wrangler.jsonc`) | A relay answer kept by Cloudflare's cache in front of the hosted relay, for as long as `Cache-Control` says. A repeat is answered from it before the Worker runs. |
| Held back | `OperationError::held_back` | | A call to a metadata source that says nothing of the title: not sent, answered with a wait, or answered by an edge page. It is no failed lookup. |
| Edge page | `RelayAddress::behind_an_edge`, `RelayAddress::answered_as_an_edge` | | An answer from something in front of the relay, told by a body that is not the relay's JSON. [metadata.md](metadata.md). |
| Relay call | `RelayCall`, `RelayAddress::busy` | `search_budget` | A search or a lookup, which a relay budgets apart. |
| Relay build | `about::BUILD` | `build` (`/about`), `BOWERBIRD_RELAY_BUILD`, `release.sh id` | A hash of everything the relay and its Worker are made of. A new one is built and deployed. Not the build, which is a version and a commit. [relay.md](relay.md). |
| Install id | `InstallId`, `VERSION_HEADER`, `INSTALL_HEADER` | `install_id`, `install_rotate`, `bowerbird-install`, `bowerbird-version` | An install's random id, sent only to a relay. |
| Feedback | `Feedback`, `FeedbackSettings`, `FeedbackId`, `SentFeedback`, `Nudge::Feedback`, `feedback` (`deploy/relay/worker/feedback.ts`) | `feedback_add`, `feedback_list`, `feedback.enabled`, `/feedback` | A report about Bowerbird that an agent sends to the project's relay after its user agrees. [relay.md](relay.md#feedback). |
| Tracker state | `TrackerState`, `trackerState` (ui) | `unset`, `ignored`, `off`, `sign_in_held`, `refused`, `paused`, `failing`, `down`, `working`, `not_read` | One word for a tracker on Settings > Trackers, the first that holds. `off`: switched off. `unset` and `ignored`: not in `tracker_list`, the second because its config item does not load. `working` reads Connected. `not_read` reads Not checked: nothing yet shows that it works. |
| Standing | `Standing`, `StandingDetail` | `standing`: `none`, `signed_in`, `working`, `refused`, `sign_in_held` | What Bowerbird holds of a tracker's sign-in now: a site session, a sign-in hold, or the site's last answer to its key. `none` when it holds nothing. |
| Indexer protocol | `IndexerProtocol` | | What the engine asks of an indexer: releases for a query, a feed page, a release's link, a search's terms. |
| Adapter | `Adapter`, `AdapterId`, `Adapters`, `AdapterIndexer` | `adapter`, `adapter_list`, `adapter_contract` | A header and a script that turn a site's pages into listings. A config item, shipped or added, that serves any number of trackers. Bowerbird sends every request. [adapters.md](../adapters.md). |
| Indexer test | `IndexerTest`, `IndexerTestInput` | `indexer_test` | One live call to a tracker's site without saving: a search page, a feed page with `feed`, or a look. `secrets` are values for that call alone. |
| Look | `AdapterIndexer::look`, `Adapter::for_a_look` | `look` | An indexer test that only gets one page of the site, for `indexer_response` to show. It needs no adapter. |
| Shipped adapter | `SHIPPED`, `ShippedAdapter` | `shipped`, `shipped_item`, `not_in_config`, `differs_from_shipped` | An adapter in the binary. A new install has each in config, where it is an ordinary item. |
| Adapter check | `AdapterCheck`, `AdapterProblem`, `AdapterProblemKind`, `Indexers::check_save`, `Indexers::check_saved`, `ListedCheck`, `RequestAsked` | `adapter_check`, `requests`, `fixtures_run`, `problems`, `passes`, `hosts_added`, `check` | What is wrong with an adapter, found with no network: its header, its source, what it yields on each fixture, and each site request asked for. Every save of one runs it. Reads Passes, or Fails with a count. |
| Adapter contract | `AdapterContract`, `AdapterContractFunction`, `AdapterContractHostFunction`, `AdapterContractFailure`, `AdapterContractLimits`, `AdapterContractParts`, `AdapterContractBody`, `AdapterContractAdapter` | `adapter_contract`, `guide`, `text` | What an adapter is written against, served from the tables the host enforces. Not the contract check. |
| Used by | `ListedAdapter::used_by`, `AdapterContractAdapter::used_by`, `Indexers::used_by`, `SecretEntry::used_by`, `SecretUse` | `used_by` | What names a thing: the trackers that name an adapter, or the config items that name a secret. |
| Last use | `LastUse`, `Secrets::last_use`, `Secrets::get` (`peek` reads without one) | `last_use`, `at`, `by`; Last used, By | When a secret's value was last read to be used, and by what. Kept in memory since the start. |
| Sign-in | `SignIn` | `sign_in`, `form` | How an adapter's site knows who is asking: the form `login` posts. Not a sign-in method, which is for people. |
| Site session | `SiteSessions`, `SiteSession`, `DaysSignIns`, `SignIns`, `SignInKind`, `SIGN_INS_PER_DAY` | `⟦access:session.<cookie>⟧`, `session_cookie`, `indexer_site_session`, `sign_ins` | The cookies a form sign-in got, kept per tracker in memory alone. Not a session. |
| Sign-in hold | `SignInHold`, `HoldWhy`, `SignInHoldRecord` | `sign_in_hold`, `sign_in_hold_clear`, `tracker.auth_hold_cleared`, `since`, `why` | No form sign-in is tried for a tracker until a person clears it. `why` is `refused` or `unexpected`; a sign-in with no answer holds nothing. |
| HTML node | `HtmlNode` | `html()` | One node of a parsed HTML page in an adapter, read with a small set of selectors. |
| Hosts | `Hosts` | `hosts` | The only hosts an adapter's requests, and its links that hold a key, may reach. |
| Address filter | `AddressFilter`, `FilteredDns` | | The banned address ranges a client is held to: `PUBLIC_ONLY` for a link off the hosts and an agent's sign-in document, `WEBHOOK` for a webhook. |
| Site request, site response | `SiteRequest`, `SiteResponse` | `request`, `response` | What an adapter asks Bowerbird to send, and what came back. Secrets stand as markers in both; the user name does not in the one a script reads. |
| Search failure | `SearchFailure`, `engine::search_failure`, `SEARCH_FAILURE_WORDS` (ui) | `failed`, `refused`, `unanswered`, `rate_limited`, `quota_spent`, `unreadable` | Why one search of a tracker failed. |
| Search terms | `SearchTerms`, `IndexerProtocol::search_terms`, `SiteRequest::terms`, `engine::asked_terms`, `release_spelling` | `terms` | The words or filter a search sends a tracker, served with the releases it brought or its search failure. |
| Page token | `PageToken`, `FeedPage` | `next` | Where the next feed page starts, as the site said. |
| Typed failure | `FAILURES`, `Failure` | `signed_out`, `site_said`, `call_limit`, `changed`, `challenge` | What an adapter throws to say why a page or sign-in failed. |
| Challenge | `bowerbird_http::is_challenge`, `HttpError::Challenge` | `challenge` | A second factor, CAPTCHA or browser check a site puts in front. Bowerbird never answers one. |
| Parser | `Parser` | `parser` | Reads a release name into fields: `FilmParser`, `ShowParser`. [parser.md](parser.md). |
| Rule | `RULE_CHAIN` entries | `rule` | Accepts or rejects a release, whatever its profile. |
| Download client | `DownloadClient`, `DownloadClientKind`, `DownloadClientNow`, `ClientDownload`, `DownloadSummary` | `download_client`, `downloads.client`, `download_list`, `client`, `seeding_since` | Adds, reads and removes downloads in its category. |
| Client test | `ClientTest`, `client_test::joint_check` | `test_client`, `client` | One call to the download client with the values of a `settings_save` that saves nothing. |
| Client state | `ClientState`, `OperationError.client_state` | `off`, `down`, `refused`, `error`, `ready` | Where the download client stands. `error`: it answers, but would not add a download or stopped one on its own error. |
| Processor | `Processor` | `processor` | Makes new files from a download's into the unpack folder, never changing the download. Unpack is the only one. |
| Container reader | `ContainerReader`, `HeaderReader`, `Container`, `Picture`, `Color` | `container_reader` | Reads a video's container headers without decoding: Matroska, MP4, AVI and MPEG-TS. |
| Matcher | `bowerbird_library::match_files` | `matcher` | Files to parts. |
| File match | `bowerbird_library::FileMatch` | | A file the matcher assigned to a part. |
| Placer | `Placer` | `placer` | Puts files in the library. |
| Sink | | `sink` | Sends events out from the event log, by its own cursor. The Jellyfin sink and the Plex server are the two. |
| Unpack folder | `Engine::remove_unpack_folders` | | The hidden `.bowerbird-unpack-<job id>` at the root of a job's media path, where its processor writes. |
| Move folder | `moving::move_folder_name` | | The hidden `.bowerbird-move-<task id>` at the root of the destination media path, where a move task writes its copy before the rename. |
| Unpack | `Unpack` | `unpack` | The processor that extracts videos from RAR and zip archives. |
| Unread archive | `Unread`, `Processed::Done::unread` | | An archive the processor could not read: damaged, encrypted, or of a kind it does not know. It refuses the release only when it may hold a wanted video. [process.md](process.md). |
| Verify | `verify` | `verify` | Checking each matched video's headers before `place`. [process.md](process.md). |
| Unchecked | `Unchecked`, `plugin::unchecked`, `ReadFailure` | `unchecked`, `storage.allow_unchecked_files`, `cannot_open`, `empty`, `cut_short`, `unreadable`, `declared_bytes` | A video whose container Bowerbird did not read. |
| Incomplete | `Incomplete`, `Incomplete::of_held`, `media_file::incomplete` | `file_incomplete` | A video that is not whole, with no doubt. Not the library's Incomplete filter. [process.md](process.md). |
| Longer | `Longer`, `media_file::longer`, `file_warnings::warn_longer`, `file_warnings::warn_placed`; `LENGTH_LABEL.longer` | `file_longer` | A held film that runs half again its listed time or more. [process.md](process.md). |
| Refuse | `Processed::Refused` | `rejected` | Giving up on a release whose bytes are wrong, or that cannot give its parts what it claimed. It becomes a refusal. |
| Blame | `Blame`, `cannot_read` | | Who acts when a finished download's file cannot be read. `Release`: the bytes are wrong, and the release is refused. `Person`: Bowerbird cannot reach the file, and nothing is refused. |
| Fake | `Fake<Trait>`, e.g. `FakePlacer`; `FakeFeed` | | An in-memory plugin for tests, in `bowerbird_core::fake` behind the `fake` feature. |
| Local run | | `local/` | Bowerbird built from this checkout beside a real qBittorrent, to check what CI does not ([#14](https://github.com/delicatematter/bowerbird/issues/14)). |

## Crossing the plugin points

The data the plugin-point traits take and return. `Release`, `ParsedRelease`, `Profile` and `ExternalIds` are at the `bowerbird_core` root; the rest sit beside their trait in `bowerbird_core::plugin`.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| External ids | `ExternalIds` | `ids` | A title's or release's ids in outside databases: `tmdb_id`, `imdb_id`, `tvdb_id`. |
| Title query | `TitleQuery` | | What a metadata source is asked: kind, name, year. |
| Title metadata | `TitleMetadata`, `PartMetadata` | | What a metadata source knows about a title and each of its parts. |
| Show status | `ShowStatus`, `Title::status` | `status` | Whether a show is `continuing` or `ended`. |
| Show type | `ShowType`, `TitleFacts::show_type`, `Title::show_type` | `show_type` | What sort of show the source says it is (`scripted`, `talk_show`, …). Automations read it; it does nothing else. |
| Release dates | `ReleaseDates` | `release_dates` | When a part comes out: `cinema`, `digital`, `physical`, or `air`. Not a release. |
| Search query | `SearchQuery` | | What the search stage asks every tracker: `film` or `show`, a show's numbering tag as `air_date` or `absolute`. |
| Download link | `DownloadLink` | `link` | Where a release is fetched from, secrets as markers. Its indexer fetches it. |
| Variable | `Variable` | `variables` | A value an adapter asks of each tracker that uses it: text, a choice, or a secret. |
| Access | `Access` | `access` | A tracker's named secret values, resolved from its config. |
| Link access | `LinkAccess` | `link_access` | Secret values a site puts in its own links, taken from its answers and kept in memory. |
| Plain parameter | `Adapter::plain_params`, `Contract::plain_params` | `plain_params` | A query parameter an adapter names as no secret (`id`). Every other query value in a link must be a secret marker. |
| Listing, listing page | `Listing`, `ListingPage` | `listings`, `next` | One release as a site reports it, and what one site response yields. |
| Recent site responses | `RecentResponses`, `RecentResponse` | `indexer_response`, `responses` | An adapter's last 4 site requests and responses, in memory, for repair. The adapter page calls them Recent answers. |
| Recorded response | `RecordedResponse`, `RequestFunction`, `TestedResponse`, `Yield`, `run_recorded` | `responses`, `yields` | A site response, real or hand-written, with the function it answered. The adapter is run on it with no network. |
| Adapter fixture | `AdapterFixture`, `FixtureExpect`, `FixtureName`, `FixtureSource` | `adapter_fixture`, `adapter_fixture_keep`, `expect`, `at_least` | A recorded response kept with an adapter under a name, and what it should yield. A shipped adapter comes with some. |
| Listing report | `ListingReport`, `ListingDrop` | `listings`, `read`, `dropped` | What the contract check made of one listing in `indexer_test`. |
| Site id | `Listing::site_id` | `site_id` | The site's own torrent id. |
| Contract check | `Contract`, `Checked`, `DropReason`, `Dropped` | `dropped`, `bowerbird_indexer_listings_dropped_total` | Turns listings into releases, dropping and counting those that break the contract. |
| Secret marker | `SecretMarker` | | What stands for a tracker's secret value at rest and in logs (`⟦access:api_key⟧`), or for a value a link may not carry, named by where it was (`⟦access:query⟧`). |
| Filled link | `FilledLink` | | A download link with its markers filled. It goes in a request and nowhere else. |
| Fetched link | `FetchedLink`, `TorrentFile` | | What the indexer gives the download client: a torrent file or a magnet. |
| Candidate | `Candidate` | | What a rule reads: the release, its parsed release and the title. |
| Decision | `Decision` | `decision` | One rule's verdict and reason for one release. |
| Verdict | `Verdict` | `verdict` | `accept` or `reject`. |
| Rule chain | `RULE_CHAIN` | | The fixed rules every release passes. Crate `bowerbird-profiles`. |
| Chain decision | `ChainDecision`, `RuleDecision` | `rules[]` | What the whole rule chain says about one release. |
| Chain settings | `ChainSettings`, `ChainSettingsOf` | `engine.languages`, `storage.allow_unchecked_files`, `matching.refuse_names_in_other_languages`, `matching.refuse_unrelated_name` | The settings the rule chain reads, all taken at one moment. |
| Name checks | `NameChecks`, `MatchingSettings::names`, `NAME_NOT_THE_TITLES`, `ALIAS_WITHOUT_YEAR` | `matching.refuse_names_in_other_languages`, `matching.refuse_unrelated_name` | The `matching` switches a release's name is judged by, all on unless set: which names count by language, and refusing a release whose name is none of the title's though its id agrees. |
| Shipped profile | `shipped_profiles`, `profiles_at_setup` | | `2160p-lossless`, `2160p-compressed`, `1080p-lossless`, `1080p-compressed`, `any`: what a new install has in `profiles.yaml`. A profile like any other. |
| Profiles | `Profiles`, `CompiledProfile`, `ProfileSummary` | `profile_list` | Every profile by id, compiled. |
| Profile check | `ProfileCheck`, `LevelCheck` | `profile_check`, `release_name`, `part_count`, `lacked`, `why`, `rule_reason`, `language_judged` | Judging a release name or a quality against a profile, level by level, and a name by the rules that need nothing else. |
| Upgrade | `CompiledProfile::upgrade`, `Upgrade`, `WantFacts::upgrades`, `WantState::done`, `Looking` | `upgrade`, `upgrading`, `wants_better`, `looks_for_better`, `unmet` | A release that replaces a media file of a want: from a higher level, or with a score higher by the upgrade threshold. A title with no want, or a canceled one, is never upgraded. |
| Client download id | `ClientDownloadId` | `client_download_id` | A download client's own id for a download. |
| Info hash | `InfoHash`, `Release::info_hash`, `TorrentHashes` | `info_hash`, `info_hashes` | A torrent's v1 id, lowercase hex. For v2 or hybrid, the SHA-256 one cut to 20 bytes; a hybrid has both. |
| Download figures | `DownloadFigures`, `downloadFigures` | `reported_state`, `bytes`, `bytes_done`, `bytes_per_second`, `upload_bytes_per_second`, `seconds_left`, `seeders`, `leechers`, `bytes_downloaded`, `bytes_uploaded`, `ratio` | What a client reports of a download beyond state and progress. `downloadFigures` picks the ones every page shows. |
| Download state | `DownloadState` | `state` | `queued`, `downloading`, `paused`, `completed`, or `error`: the client stopped it on its own fault, and it waits. |
| Download progress | `DownloadProgress` | `Job::download`, `downloads`, `reported_at` | A running download as its client last reported it, with its parts. |
| Stopping | `DownloadProgress::stopping`, `DownloadSummary::stopping` | `stopping` | A running download none of whose jobs still want a part of it. They let go of it at the worker's next round. |
| Live read | `Engine::read_live_progress`, `Engine::keep_states` | | Every running download, read every 2 s while a live stream is open. Only a new state is stored. [downloads.md](downloads.md). |
| Download file | `DownloadFile` | `files[]` | One file of a download, or one a processor made: path and bytes. |

## Indexers

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Feed | `Feed`, `IndexerProtocol::feed_page` | `feed`, `feed_list`, `new_releases` | An indexer's list of its newest releases, polled by the `new_releases` schedule. |
| Cursor | `Cursor` | `cursor` | The newest release a feed's last complete poll processed, passing over those dated ahead of now. |
| Gap | `FeedRow::gap_opened_at`, `FEED_GAP_LABEL` | `gap_open` | A poll that did not reach its cursor, so releases may have been missed. [trackers.md](trackers.md). |
| Staggered search | `Engine::missing_searches`, `queue_missing`, `task::search_starts`, `OwedSearch::missing_only`, `FeedRow::missing_searched_at` | Task kind `title.search_missing` | One search of everything missing on one tracker, a minute apart, after it is added or has a gap. [searching.md](searching.md). |
| Seen | `feed::SEEN_FOR` | `release_seen` | A release id a feed showed: not judged again for 14 days. `feed_release` keeps the whole release as long, for a tracker that is cross-seeded to. |
| Feed reject | `FeedReject`, `feed_reject::for_title` | `feed_reject` | A feed's release turned down for a title with an open want. Not a refusal. |
| Daily quota | `RateLimit::daily`, `Quota`, `QuotaToday` | `daily`, `quota`, `used`, `reserved`, `left`, `kept_for_feed`, `resets_at`, `quota_resets_at` | Calls a tracker may take from 00:00 UTC to the next, searches and feed polls together. |
| Waiting | `SearchWait`, `NotSearched::waits`, `TaskWait`, `OwedSearch` | `waits`, `rate_limited`, `quota_spent`, `unanswered` | A queued search that none of its trackers takes for now: a pause the site asked for, no free turn soon, a spent quota, or no answer to the last call. It goes on by itself. |
| Category | `Release::category`, `Listing::category` | `categories`, `site_categories`, `every_category`, `category` | A site's own word in an adapter's header, mapped to a kind and sometimes to an audio language. A release keeps the one it was listed under. |

## Parsing

What the parser reads from a release name.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Parsed release | `ParsedRelease` | `parsed_release` | Everything one release name says. Its titles are names as written, not titles. |
| Absolute number | `AbsoluteNumbers` | `absolute_numbers`, `absolute` | A part's place counted across all seasons, as anime names it: the source's own number, else counted. |
| Air date | | `air_date` | The day a daily show's part aired, `YYYY-MM-DD`. |
| Season pack | |  | A release of whole seasons (`ParsedRelease::is_season_pack()`). Not chosen for one missing episode unless a person picks it. |
| Extras | `ParsedRelease::extras`, the rule `reject_extras` | `extras` | A show release of bonus material: a season then `EXTRAS`, `Bonus`, `Featurettes` or the like, and no episode number. It holds no part and is no season pack. |
| Batch | | | An anime release of a range of absolute numbers, `(01-12)`; not a season pack. |
| Season part | | `season_part` | The `2` of `S03 Part 2`: some of a season's parts, not saying which. |
| Quality | `Quality` | `quality` | What a release or media file is: source, resolution, modifier, codec, HDR, audio, 3D, interlaced, and size per part. It ranks nothing. |
| 3D | `Quality::three_d` | `three_d` | A stereoscopic picture: full 3D, side by side or over-under. No profile takes it. |
| Interlaced | `Quality::interlaced` | `interlaced` | Named with an `i` height, as `1080i`. No level reads it. |
| Quality words | `bowerbird_core::words`, `qualityLabel` (UI) | | The one way a quality is written for people: `Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8GB`. |
| Source | `Source` | `source` | Where the video came from: `cam` … `blu_ray`. A cam, or cinema recording, is any of `cam`, `telesync`, `telecine`, `workprint` (`pre_release`), and no profile takes one. |
| Resolution | `Resolution` | `resolution` | `480p` (all SD below 576), `576p`, `720p`, `1080p`, `2160p`. |
| Modifier | `Modifier` | `modifier` | What was done to the source: `remux`, `disc`, `raw`, `screener`, `regional`. |
| Revision | `Revision` | `revision` | How often a release was redone (PROPER, REPACK, `v2`). It ranks equals, and is never a reason to upgrade. |
| Codec | `Codec` | `codec` | A video codec, as a release's name or a file's video track states it: `h265` … `vp9`. |
| HDR | `Hdr`, `Hdr::of`, `Hdr::facts` | `hdr` | Dolby Vision or not, and the HDR base, in one value: `hdr10`, `hdr10_plus`, `hlg`; `dolby_vision` (no base); `dolby_vision_hdr10`, `dolby_vision_hdr10_plus`, `dolby_vision_hlg`. |
| Audio | `Audio` | `audio` | An audio format, from a release's name or a file's audio track: `aac` … `pcm`. A name reads every DTS-HD as `dts_hd`; only headers tell `dts_hd_ma` from `dts_hd_hra`. |
| Hardcoded subs | `HardcodedSubs` | `hardcoded_subs` | Subtitles burned into the picture. |
| Release group | `group::Group`, `Blanked` | `group` | Who made a release, usually the `-GROUP` at its end. Every reader of quality, revision, subtitles, 3D or language takes the name with it blanked out. |
| Edition | | `edition` | A cut of a film, as written: `Director's Cut`, `IMAX`. |
| Language | `Language` (`Language::from_code` reads a metadata code), `Spoken` (its points on Languages and whether it is stated alone), `ReleaseLanguage` (a language a release holds and its `LanguageFrom`), `release_explain`'s `languages` | `language` | An audio language; `original` is the film's own. `LanguageFrom` says where a release's came from. |
| Languages | `Languages`, `LanguagePoints`, `EngineSettings::languages` | `engine.languages` (`language`, `points`), the rule `languages` | The languages taken, each with its points. Their order means nothing. |
| Language standing | `Languages::spoken_of`, `DecidedBy::Language` | `language` (`decided_by`, older rows only), `language_standing` (older events only) | A file's language points on Languages, one row of its score. It never makes a file want better. |

## Import

What Radarr and Sonarr hold, brought over once, or every hour in shadow. Crate `bowerbird_compare::import`. Not the library scan.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Import | `Importer`, `import_item`, `ImportCounts`, `ImportState`, `Event::ImportFinished`, `Nudge::Import` | `import_check`, `import_run`, `import_get`, `counts`, `files_moved`, `import.finished` | Reading a Radarr, a Sonarr or both into the library, never writing to them. Once at setup, or in shadow every hour. [import.md](import.md). |
| Import source | `ImportSource`, `ApiKey` | `radarr`, `sonarr`, `radarr_url`, `radarr_api_key`, `sonarr_url`, `sonarr_api_key` | Radarr (films) or Sonarr (shows), read over its v3 API. The import never stores its key; a Compare connection stores its own. |
| Source item | `SourceItem`, `SourceFile`, `ShowMonitoring` | `monitored` | A film or show as its import source holds it. |
| Skip reason | `SkipReason`, `SkippedItem` | `skipped`, `skipped_by`, `no_ids`, `removed`, `files_elsewhere`, `unmonitored`, `nothing_wanted`, `ended`, `locked` | Why a run left a film or show out, kept per item in `import_get`. Not the part state `skipped`. |
| Root folder | `SourceItem::root_folder`, `RootFolders`, `RootFolderFound` | `root_folders`, `radarr_root_folders`, `sonarr_root_folders` | The folder an import source keeps a film or show under, as that source sees it. Not a media path. |
| Unseen folder | `UnseenFolder`, `unseen::Looked`, `FolderLooked`, `FolderAnswer` | `unseen`, `suggested`, `import_folder_check`, `import_rescan`, `import_unseen_folder`, `import_waiting` | In setup, an import source's folder none of whose files are found here. |
| Import offer | `ImportOffers`, `Offered`, `offerRows` | `offers`, `import_offered` | The download client, Prowlarr or other indexer an import source uses, offered in setup for a person to save, without its password or key. |
| Indexer not offered | `IndexerNotOffered`, `IndexerLeftOut` | `left_out`, `usenet`, `kind`, `address`, `off` | An indexer of an import source that does not become a tracker, and why. |
| Source profile | `SourceProfile`, `ProfileMapped`, `SourceItem::quality_profile` | `profiles`, `radarr_profiles`, `sonarr_profiles`, `import_profile` | An import source's quality profile, and the profile its items take. |
| Outside every media path | `MediaPaths::locate` | `outside`, `files_outside` | A file an import source holds under no media path. It is counted, never adopted. |

## Compare

In shadow, Bowerbird's choices set against what Sonarr and Radarr grabbed. "Their" means Sonarr's or Radarr's. Crate `bowerbird-compare`; the engine never calls it. [compare.md](compare.md).

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Compare connection | `CompareSettings`, `Connection` | `compare` (the settings section), `compare.sonarr.url`, `compare.sonarr.api_key`, `compare.radarr.url`, `compare.radarr.api_key` | A stored Sonarr or Radarr: its address in settings, its key a secret under `compare.`. |
| Compare test | `Arr::reach`, `Reached` | `compare_test`, `ready`, `down`, `refused`, `wrong_app` | One call to a stored connection, answered in the client state's words. `wrong_app`: something else answered. |
| Compare poller | `Poller`, `POLL_EVERY`, `IMPORT_EVERY`, `Nudge::Compare`, `WarningKind::HistoryUnreadable`, `Importer::run_added` | `compare`, `history_unreadable` | Shadow's own loop: it reads each connection's history, runs Compare searches and runs the import. Not a schedule. |
| Compare page | `Compare`, `sidesOf`, `whyOf` | `/compare` | The page over `compare_list`, in Activity's place in the header while in shadow. One line per row: the outcome, both scores, Diff and why. |
| Unexpected | `unexpected` | | A Compare row where Bowerbird did worse: it scores lower than they do, or took nothing with no file held or their release ruled out. Red, and open from the start. |
| Compare record | `CompareRecord`, `RecordKind`, `ComparedPart` | `compare_record`, `grabbed`, `imported`, `failed`, `deleted` | One record of their history, keyed by source and their record id. `deleted`: an upgrade replaced their file. |
| Grabbed from | `GrabbedFrom` | `grabbed_from`, `feed`, `search`, `pick`, `push`, `score` | What found their grab: their RSS sync (`feed`), their search, a person's pick there, or a push from outside. `score` is their custom format score. Not Bowerbird's feed, search or Choose. |
| Read point | `compare_record::read_to` | `compare_read`, `read_to` | How far a source's history is read: its newest record, or when reading began. |
| Read back | `READ_BACK` | | The first read of a source, which starts 30 days back. |
| Compared from | `compare_record::compared_from`, `Engine::follows_releases` | `compare_from`, `compared_from` | From when a source's grabs are compared, set once. A grab before it is no row and is not searched for. |
| Compare search | `CompareSearch`, `Taken`, `compare_search::due`, `Engine::list_releases_held_at`, `RuledOutBy::Search` | `compare_search`, `seen`, `search` | Compare's one search for a grab of theirs Bowerbird has no choice for, judged against the file held at their grab. `seen: false`: every tracker answered and none listed their release. |
| Last read | `compare_record::last_read`, `CompareRead`, `CompareReads` | `compare_last_read`, `read_at`, `reads`, `late` | When a source's history last answered. `late`: over two polls ago, or never since the first poll began. |
| Compare row | `CompareRow`, `TheirCell`, `BowerbirdCell`, `TheirLine`, `BowerbirdLine` | `compare_list`, `theirs`, `bowerbird`, `lines`, `nothing` | One film, or a show's episodes with the same releases, joined by TMDB id, or by TVDB id with season and episode. Each side's cell holds its lines, or `nothing`: why it chose nothing. `facts`: what its latest release is scored by. |
| Named (Compare) | `NamedNumbers`, `namedWords` | `named`, `named_differs` | The season and episode their release's name gives. `named_differs`: they are none of the row's. |
| Compare outcome | `CompareOutcome`, `CompareCounts` | `outcome`, `matched`, `differed` | A Compare row's one word; see the table below. `CompareCounts` counts films and shows, one with a differed row as differed alone. |
| Bowerbird's nothing | `BowerbirdNothing`, `SameAsTheirFile` | `nothing`, `not_wanted`, `not_matched`, `not_listed`, `refused`, `ruled_out`, `choosing`, `same_as_their_file`, `not_seen` | Why Bowerbird did not choose their latest release. [compare.md](compare.md) has the causes in order. |
| Your file (Compare) | `CompareRow::your_file` | `your_file` | The file held, whose score stands for a side that took nothing: the mean over a row's episodes, absent unless each held one. |
| Choice kind | `ChoiceKind` | `kind`, `missing`, `higher_level`, `same_level` | What a shadow choice does for its part: fills it, or replaces the held file from a higher level or the same one. Not a media kind. |
| Shadow plan | `ShadowPlanOutput`, `UnmetTitle`, `HeldQuality`, `AtTarget`, `LeaveUpgrades` | `shadow_plan`, `shadow_leave`, `unmet`, `missing` | The titles with files that a release at their profile's target would replace, and what leaving shadow does with them: queue, lock or skip. |
| Their nothing | `TheirNothing`, `FileCutoff`, `their_nothing` | `nothing`, `compare_cutoff`, `compare_cutoff_read`, `met`, `not_met`, `no_file`, `not_read`, `not_connected` | Why Sonarr or Radarr chose nothing where Bowerbird chose, from what the last import read of their file: its cutoff `met` or `not_met`, `no_file`, `not_read` or `not_connected`. |
| Ruled out by | `RuledOutBy` | `by` | Who judged a Ruled out release: a job, a feed or a Compare search. Not the rules' `RuledOut`. |
| Compare verdict | `CompareVerdict`, `bowerbird_profiles::judge`, `OnDisk` | `verdict`, `takes`, `turned_down` (`by`), `other_title`, `other_part`, `size_unknown` | What Bowerbird makes of a Not seen row's release, judged now by its name: Takes, Turned down, Other title, Other episode or Size unknown. Not the rules' verdict. |

| Outcome | snake_case | When |
|---|---|---|
| Matched | `matched` | The two scores are closer than the upgrade threshold. A side that chose nothing has the held file's score. Not a want's Matched. |
| Differed | `differed` | The scores are further apart, or a side has none. |

## Operations and surfaces

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Operation | `Operation` | `operation` | One capability, defined once, reachable from every surface. |
| Registry | `Registry`, `Reply` | `registry` | Holds every operation; the single dispatch path. |
| Tool class | `ToolClass` | | The most an operation can do: Read, Live read, Settings, Download, Files or Person. Its MCP hints follow from it, and [the guide for agents](../agents.md) lists every tool by it. |
| Operation spec | `OperationSpec` | | A registered operation with its types erased: name, description, schemas. |
| Surface | | `surface` | A way to reach operations: REST or MCP. |
| Caller | `Caller` | `caller`, `by`, `callers` | Who is calling: a user by a session (`OidcUser` when OIDC made it) or by the proxy (`ProxyUser`), or a token. An event's `by` is its caller, or none when Bowerbird acted alone. |
| Call context | `CallContext` | | Per-call input besides the arguments: the caller. |
| Operation error | `OperationError`, `ErrorKind` | `error`, `kind` | The one error shape: kind, message, hint. The hint is for agents. |
| Page | `Page`, `Offset`, `Limit`, `bowerbird_core::page` | `offset`, `limit`, `items`, `total`, `next_offset` | How every list answers: `items`, `total`, `next_offset`. Not a UI page. |
| UI | | `ui` | The web app, served at `/`; a client of REST, not a surface. |
| Event group | `EventGroup`, `GROUP_LABEL` (UI) | `?event=<group or name>` | Activity's event filter groups: Wants, Downloads, Library, Warnings, Trackers, Settings. |
| Search bar | `SearchBar` (UI) | | The UI's one field for finding a film or show by name. Not the search stage. |
| Search row | `SearchRow` | | One result of a search by name, as the relay serves it. It has no overview; the rest comes with the title's lookup. |
| Frame | `Frame`, `Progress`, `MAX_FRAMES` (UI) | | One cell per part on a library card and a season's strip. Not a video frame. |
| Settings subpage | `SettingsPage` (UI), `ui/src/settings-homes.json` | `/settings/<page>` | One area of the UI's Settings, with the keys and config kinds homed on it. |
| Organizer | `Organizer`, `ui/src/organizer.ts` | `/?organize` (the library's Organize button) | The library's table for marking many titles for a new profile, a media path, Locked or a removal, then applying the marks as tasks. |
| Tuner | `Tuner`, `TUNER_PATH` (UI), `ui/src/tuner.ts`; `release_rank`, `Engine::rank_releases` | `/settings/tuner` | The Settings page of `scoring`, each tracker's points and every profile, with held titles ranked by the engine under what is tried. Nothing is saved until Save in Preview. |
| Preview | `previewed`, `Preview`, `PreviewDialog`, `previewRows` (UI); `Engine::tuning_work`, `TuningWork` | `settings_save`'s `plan`, `searches`, `replacements`, `unknown`, `ruled_out` | The dialog the tuner's button opens: what a save would change, estimated from the store with no tracker asked. |
| Mark | `Mark`, `Marks`, `MarksState` (UI) | | An organizer row's change waiting for Apply: a profile, a media path, Locked, Remove, or a file's Replace, Ignore or Unignore. Kept only in the page. |
| Library doctor | `doctor` (`bowerbird-library`), `Opened`, `FINDINGS_SORT` (UI) | `findings`, `/?organize&sort=findings` | The organizer's check for wrong files: it scans every media path, then shows each held file's findings on its row. [process.md](process.md). |
| Finding | `Finding`, `FindingKind`, `doctor::findings`, `ListedTitle::findings`; UI `FindingWord`, `findingWords` | `finding`, `short`, `long`, `unreadable`, `no_audio`, `duplicate`, `found_minutes`, `listed_minutes`, `other` | One sign that a held file is the wrong one, worked out when listed and never stored: `short`, `unreadable`, `long`, `no_audio` or `duplicate`. |
| Ignored finding | `doctor::set_ignored`, `FileIgnore` | `finding_ignored`, `file.ignore`, `ignored` | A file whose findings a person set aside. It is still listed, and reads Ignored. Not an ignored path. |
| Replace (mark) | `doctor::ask_replace`, `FileReplace`, `warning::want_parts_again`, `FileMark` (UI) | `replace_asked`, `file.replace` | A person's ask to fetch one held file again, past Locked and the upgrade threshold. The file stays until a new one passes every check. Not Choose. |
| Pick (row) | `picked` (UI) | | Organizer rows chosen to be marked together. Not Choose. |
| Listed title | `ListedTitle` | `media_path_id`, `added_at`, `hdr`, `per_hour`, `target` | A title as `title_list` serves it: its summary, its media path, when its newest file arrived, and its files' HDR and size per hour. |
| Build | `bowerbird_core::build` | `version`, `commit`, `stamp`, `BOWERBIRD_VERSION`, `build::Version` | Which Bowerbird a binary is: its version, `X.Y.N`, and the commit it was built from. [release.md](../release.md). |

## Auth

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| User | `User`, `UserId`, `Email` | `user`, `user_id`, `email`, `user_add`, `user_list`, `user_set`, `user_remove`, `user.added`, `user.changed`, `user.removed`, `user_name` (what Activity called them: display name, else email; for `user.changed`, before the change) | Someone who signs in, known by their email. Every user may do everything. `user_name` is what Activity called them at the time. |
| Display name | | `display_name` | What the UI calls a user. |
| Sign-in provider | `SignInProvider`, `AuthSettings::oidc_on`, `Auth::provider_running`, `SignInMethods` | `auth.provider`, `signed_in_by` | The one way people sign in beside a password: OIDC or a proxy. `provider` is the saved choice, `provider_running` what started. [auth.md](auth.md). |
| Proxy | `Proxy`, `Proxy::vouched` | `auth.google_iap`, `auth.cloudflare_access`, `auth.pomerium`, `auth.aws` | What stands in front of Bowerbird, signs people in and signs a header that says who they are. [auth.md](auth.md#a-proxys-signature-signs-in-each-request). |
| Password sign-in | `PasswordSettings::enabled`, `Auth::password_sign_in`, `Auth::passwords_on`, `Claims::Ui` `by_oidc`, `Caller::OidcUser`, `WarningKind::PasswordSignIn` | `auth.password.enabled`, `password_sign_in` | Whether a password signs in or may be set. It can be off only while a sign-in provider is chosen. [auth.md](auth.md). |
| Sign-in limit | `SignInLimit`, `PasswordSettings::tries`, `PasswordSettings::hourly_tries`, `AuthError::TooMany` | `auth.password.tries`, `auth.password.hourly_tries` | How many password sign-ins are tried, by everyone together. Kept in memory; a sign-in provider has none. |
| DNS name | | `server.public_url` | The address people open Bowerbird at. OIDC and HTTPS need it. |
| Allowed emails and domains | `AuthSettings::allows_someone`, `Auth::provider_allows_no_one`, `WarningKind::ProviderAllowsNoOne` | `auth.allowed_emails`, `auth.allowed_domains`, `provider_allows_no_one` | Who the sign-in provider signs in: an email in the first list or at a domain in the second. With both empty, nobody. |
| Redirect URL | `SIGN_IN_PAGE` | `/sign-in` | The DNS name plus `/sign-in`: where the OIDC provider sends the browser back. |
| Custom certificate | `CustomCertificate`, `CustomCertificateSettings`, `CertificateFiles`, `Certificates`, `CertificateState`, `CertificateWord`, `WarningKind::CertificateFailed`, `WarningKind::CertificateEnding` | `server.custom_certificate`, `certificate` (`system_info` field), `certificate_failed`, `certificate_ending` | A certificate and key another tool keeps as files, with which Bowerbird serves HTTPS. [https.md](https.md). |
| Setup | `SETUP_PATH`, `ANONYMOUS_PATHS` | `/auth/setup`, `/setup` | Creating the first user while none exists: the one write without a sign-in. |
| Credential | `Claims` | `credential`, `aud`, `kind` | A session or a token: a JWT under the signing key plus its `credential` row. |
| Session | `SessionId` | `session` | One sign-in to the UI, for 30 days. |
| Signing key | `SigningKey` | `auth.session_signing_key` | The HMAC key every session and token is signed with, a secret. |
| Token | `Token`, `TokenId` | `token`, `token_id`, `token_list`, `token_add`, `token_set`, `token_remove`, `token.added`, `token.changed`, `token.removed` | The sign-in of an agent, a script or a scraper, as the user who allowed it. MCP login makes one, or a person by hand with `token_add`. |
| Scope (of a token) | `TokenScope`, `OPERATIONS`, `Operation::also_needs`, `OperationError::lacks` | `scopes`, `token_scope`, `token.refused` | One thing a token may do: `read`, `request`, `manage`, `delete` or `metrics`. Not a want's scope. [auth.md](auth.md#a-token-has-scopes-a-person-has-all-of-them). |
| Token value | `TokenValue` | | A presented bearer JWT before it is verified. Never logged. |
| MCP login | `McpLogin`, `Agent`, `authenticate_agent` | `server.public_url`, `auth.token_lifetime`, `/authorize`, `/auth/consent`, `/auth/token`, `mcp_url` | How an agent gets a token: MCP's own authorization flow, with Bowerbird as the authorization server. |

## Cross-cutting

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Event | `Event`, `EventId` | `event`, `event_id`, `name` | Something that happened, on the bus and in the event log. |
| Theme | `appearance::Theme`; UI `themes.json` | `theme`, `appearance.theme` | The set of colors every page is drawn in, one of a fixed list. |
| Release chosen, sent, placed | `Event::TitleMatched`, `TitleDownloadStarted`, `TitlePlaced` | `title.matched`, `title.download_started`, `title.placed` | One event per job step from `decide` to `place`. |
| Tracker failing | `FailingCause`, `WarningKind::IndexerFailing` | `indexer_failing`, `failing`, `failing_cause` | A tracker that needs a person: the site refused it, or its adapter no longer fits the site. Not a refusal. |
| Tracker unanswered | `WarningKind::TrackerUnavailable`, `UNANSWERED_FOR`, `REFUSED_FOR`, `OperationError::unanswered`, `engine::unanswered` | `tracker_unavailable`, `unanswered_since` | A tracker whose calls have had no answer since its last one. [trackers.md](trackers.md). |
| Start tries | `bowerbird_core::start::tried`, `START_WAITS` | | An outside call right after a start, tried again before it is a warning. [metadata.md](metadata.md). |
| Release refused | `Event::TitleRefused` | `title.refused` | A refusal. |
| Shadow choice | `Event::TitleShadowMatched`, `Job::shadowed_at`, `JobRecord::shadowed_over`, `JudgedFrom`, `job::JUDGED_NOT_TAKEN` | `title.shadow_matched`, `shadowed_at`, `replaces`, `shadowed_over`, `judged again: not taken` | In shadow, the release a job would fetch, recorded instead. Not Choose. |
| Download replaced | `Event::TitleDownloadReplaced` | `title.download_replaced`, `replacement` | A running download removed and another release started, in one event. Its release is refused, unless the cause is `bettered`. |
| Retired word | `Word`, `Word::Retired`, `record::decode_listed` | | A stored word an older build wrote that its enum no longer names. It reads, and is served, as its raw text. |
| Event log | | `event_log` | The `event` table. Rows are only added, but for retention and one rewrite of old spellings at open. |
| Retention | `retention`, `Retention`, `Pruned`, `PruningSettings`, `Event::HistoryPruned` | `pruning.keep_activity`, `pruning.keep_jobs`, `history.pruned`, `oldest_at` | Deleting old events and finished jobs, by the `pruning.*` settings and the `pruning` schedule. [wants.md](wants.md). |
| Schedule | `Schedule`, `ScheduleId`, `ScheduleName`, `Schedules`, `ScheduleDefault`, `SCHEDULE_DEFAULTS`, `ScheduleRef`, `ScheduleDefault::follows`, `ScheduleDefault::fixed`, `Follows`, `LAUNCH_WAIT` | `schedule`, `schedule_list`, `schedule_set`, `schedule_run`, `schedule.changed`, `follows`, `fixed` | One of the fixed timed jobs. [schedules.md](schedules.md). |
| When | `Schedule::when`, `schedule::read_when` | `when` | How often a schedule runs: a span of at least `1m`. |
| Span | `Span`, `NotASpan` | `span` | A length of time as people write it, largest part first: `1w2d`, `6h`, `90s`. Every setting and served value that is a length of time is one, and its key names no unit. Not a tracing span. |
| Size | `Size`, `NotASize` | | A number of bytes as people write it, in powers of 1,000: `700MB`, `40GB`, `1.5TB`. A measured one is rounded to three digits. |
| Rate | `Rate`, `NotARate` | `rate`, `per_hour` | A size per hour of running time, `1.8GB/h`: what a level measures. Not a rate limit, and not a bitrate (`Mb/s`). |
| Percent | `Percent`, `NotAPercent` | `percent` | A number with `%`, `10%`: every setting that is a share. |
| Frequency | `Frequency`, `NotAFrequency` | `frequency` | A count per span, `6/m`, `1000/d`, `1/2h`: every setting that is a count per time. Not a rate. |
| Schedule run | `ScheduleRun`, `ScheduleRunId`, `Outcome`, `Event::ScheduleRan`, `Nudge::Schedule` | `schedule_run`, `schedule.ran`, `running_since`, `outcome` | One run of a schedule. |
| Run cause | `RunCause`, `RUN_CAUSE_LABEL` | `cause`, `first_tracker`, `watch_sync_on`, `watch_sync_off`, `prowlarr_saved`, `list_saved` | What started a schedule run that neither its time nor a caller started. Pages say Tracker, Sync on, Sync off, Prowlarr saved, List saved. |
| Onboarding | `OnboardingState`, `Event::OnboardingSkipped`, `ONBOARDING_PATH`, `onboarding::unfinished`, `closedBySetup`, `stepMark`, `STEP_MARK_WORDS` | `onboarding_get`, `onboarding_skip`, `onboarding.skipped`, `unfinished`, `/start` | The steps after Setup, on `/start`. |
| Logged event | `LoggedEvent` | | An event with its log `id` and `happened_at`. |
| Event bus | `EventBus` | `event_bus` | The in-process broadcast of logged events, after commit. |
| Sink cursor | `SinkName` | `sink_cursor` | The last event a sink is done with. |
| Sink failing | `Event::SinkFailed`, `SinkStatus` | `sink.failed`, `sink_list`, `failing`, `failed_at` | A sink that could not send. |
| Nudge | `Nudge` | `nudge` | A hint on the bus that something changed without an event. Never logged. One a page may have missed becomes a `reload`. |
| Live stream | `LIVE_PATH`, `LiveMessage`, `Hub` (UI) | `/api/v1/live` | The server-sent events the UI reads: logged events, nudges and `reload`. |
| Outlets | `Outlets` | | What `serve` runs beside the registry: the sinks and the live stream. |
| Jellyfin sink | `JellyfinSink`, `JellyfinSinkId` | `jellyfin_sink` | A sink that tells Jellyfin which folders changed. Pages call one a Jellyfin server. |
| Watch data | `WatchData`, `WatchHistory`, `watched::store` | `watched`, `sync_watch_data`, `watch_sync`, `unwatched` | What a player last said was watched of a title. The library's Never watched filter and Last watched sort read it. Not `bowerbird_metadata::Watched`, a wrapper around the metadata source. |
| Jellyfin test | `Jellyfin::reach`, `Reached` | `jellyfin_test` | One call to each Jellyfin sink with its key, answered in the client state's words. `wrong_app`: something else answered. |
| Plex server | `PlexServer`, `PlexServerId`, `Plex` | `plex_server`, `url`, `token` | A sink that tells Plex which folders changed, and a Plex that Bowerbird reads watch data from. Its token is a secret under `plex_server.<id>.`. |
| Plex test | `Plex::reach`, `Reached` | `plex_test` | Whether each Plex server answers with its token, in the client state's words. `wrong_path`: a path mapping points into none of its libraries. |
| Script | `Script` | `source`, `code` | The Rhai code in an adapter's `source`, or an automation's `code`. |
| Script host | `ScriptHost`, `ScriptLimits` | `script_host` | Compiles scripts and runs them under limits. |
| Host function | `host_functions`, `HOST_FUNCTIONS` | | A Rust function the script host hands to scripts: their only way to reach outside. |
| Entry function | `ScriptFunction` | `function` | The script function a caller names. |
| Settings | `Settings` | `settings` | How the process runs: `settings.yaml`, then the environment, which wins over it, then `--log-level`, which wins over both. [settings.md](settings.md). |
| Settings section | `SettingsSection`, `<Area>Settings` | | Part of the Settings under its own top-level key. |
| Matching settings | `MatchingSettings` | `matching` | The switches of the checks that refuse a wrong release or file, each on unless set. Matching by id, name and year has none. Not the match or the matcher. |
| Security settings | `SecuritySettings`, `UnpackLimits` | `security` | Whether a program refuses a torrent, and the limits on what an archive or a torrent may ask for before it is refused. Not sign-in, which is `auth`. |
| Webhook settings | `WebhookSettings` | `webhook` | How long a webhook that is not taken is sent again. Its URL and headers are its automation's. |
| HTTP settings | `HttpSettings`, `RequestTimeout` | `http`, `http.request_timeout` | How long one request to another service may take. Webhooks, OIDC and an agent's sign-in have their own. |
| Config folder | `Folders::config` | `/config`, `--config-folder` | The database, the config files, `secrets/`, `install_id` and `bowerbird.lock`. |
| Config lock | `ConfigLock` | `bowerbird.lock` | A lock `serve` takes on a file in the config folder before it touches anything there. A second `serve` on the folder ends at once. `bowerbird secret` does not take it. |
| Secret | `Secrets`, `SecretName`, `Plaintext`, `Event::SecretSaved`, `Event::SecretRemoved` | `secrets`, `secret_list`, `secret_remove`, `secret.saved`, `secret.removed`, `<name>.sealed`, `bowerbird secret` | A value sealed at rest, one `.sealed` file each. A field holds its name or, left empty, uses the one under its own key. [secrets.md](secrets.md). |
| Secrets key | `KEY_FILE` | `/key/key`, `--key-folder` | The AES-256 key that seals and opens every secret. |
| Secret input | | `writeOnly` | An operation input sent, never answered back. |
| URL field | `url_field::check` | `url`, `qbittorrent.url`, `server.public_url`, `auth.oidc.issuer` | An address held in config or settings: http or https, no userinfo, query or fragment. |
| Effective settings | `Effective` | | The Settings after every section is claimed. |
| Origin | `Origin`, `Settings::set_by_flag`; UI `originMark`, `StateMarks` | `origin`, `origins` | Where a setting's value came from: default, file, environment or flag. A form shows Default, File, or Pinned for the last two. |
| Pinned | `Field::pinned`, `Effective::pinned`, `SettingsSection::PINNED`; UI `PinnedText` | `pinned` | A setting the environment or a flag sets: no save changes it. Not the title's Locked. |
| Saved settings | `SavedSettings`, `SETTINGS_FILE`, `Event::ConfigUpdated`, `Exit::Restart` | `settings_get`, `settings_save`, `settings.yaml`, `config.updated`, `restarting` | Settings, config and secrets changed through `settings_save`. |
| Restart hold | `RESTART_HOLD`, `Nudge::Restarting`, `SavedSettings::restart_in` | `restart_in`, `restarting` (nudge), `started_at` (`system_info`) | The 3 seconds between a save that needs a restart and the restart, counted down on every open page. |
| Restart line | `RestartWatch`, `useRestartLine`, `restarted` (UI) | | The line under the header on every open page while Bowerbird restarts: the countdown, "Connecting…", "Offline" and "Back online". |
| Unknown key | `UnknownKey`, `drop_unknown` | | A key no field names, in a file or a `BOWERBIRD_*` name. In a file it is a wrong value. A variable is left out, and the log names it. |
| Needed setting | `Need`, `SettingsSection::needs`, `SettingsNeeded`, `WarningKind::SettingNeeded` | `setting_needed` | A setting that a feature which is on lacks. The feature stays off, and a warning names the key. |
| Live section | `Live`, `Settings::section` | | A settings section's value in force. A save changes it at once, unless it changes a restart key. |
| Restart key | `SettingsSection::RESTART`, `Field::restarts` | `restarts` | A setting that only a restart of `serve` applies, with why. |
| Field | `Field`, `Shape`, `fields_of` | `fields`, `shape`, `pinned`, `restarts`, `description`, `example`, `x-order` | One key of a settings section or config kind as an input sees it. |
| Draft | `DraftProvider`, `useDraft`, `ui/src/draft.ts`, `OwnEdit` (UI) | | The unsaved edits of a Settings subpage or a list item's form. An `OwnEdit` is one the page saves by its own operation. |
| Item form | `Dialog`, `DraftDialog`, `FormPage`, `DraftPage` (UI) | `/settings/trackers/<id>` | What a list's Add and Edit open: a dialog for a few fields, or a page for a thing with sections. |
| Store | `Store` | `store` | The one SQLite file holding state and the event log. |
| Tables | `Tables`, `TABLES`, `Tables::at_open` | `tables.sql` | One area's `CREATE ... IF NOT EXISTS` statements, run at every open. `at_open` then rewrites what an older build stored. |
| Document | | `body` | A table whose row is an id, a few fixed columns and `body`, its record as JSON. |
| Record | `record::encode`, `record::decode`, `ScheduleRecord`, `UserRecord`, `RateLimitRecord`, `JobRecord`, `StepRecord`, `CollectedRecord`, `MatchAttemptRecord`, `FeedRecord`, `TitleRecord`, `PartRecord`, `WantRecord`, `WarningRecord`, `SignInHoldRecord`, `CompareRecord` | | The struct a Document's `body` holds. |
| Config | `Config` | `config` | What a person or an agent changes through `settings_save`, in nine YAML files. Crate `bowerbird_settings::config`. |
| Config file | `ConfigFiles`, `KindFile`, `Content` | `config/<name>.yaml`, `version`, `edited_at` | The one file of a config kind, or of the settings. |
| Config patch | `ConfigPatch`, `Changed`, `move_key`, `PATCHES`, `Upgrade` | `update`, `from`, `to`, `notes` | What a release changes in one config file. `version` counts those applied. |
| Update conflict | `Conflict`, `Differing`, `WarningKind::UpdateConflict`, `HeldBack` | `update_conflict`, `yours`, `ours`, `held_back` (`config.updated`) | A field that a person and a release both changed, until the person picks. `held_back` names those of one update. |
| Start check | `START_CHECKS`, `StartError` | | A function that reads the loaded config and returns what refuses the start. |
| Item off | `WarningKind::ItemOff` | `item_off` | A config item that fails its own check, left out with a warning. |
| Newer file | `WarningKind::NewerFile` | `newer_file` | A config file with more patches applied than this build has. |
| Config kind | `ConfigKind`, `KindItems` | `kind` | One sort of config item, e.g. `library`. Not a media kind. |
| Config item | `Item`, `ConfigItemId`; UI `ItemTrouble` | `item`, `id` | One entry of its kind's file; its key there is its id. One that does not load reads Invalid. |
| Kind receiver | `KindReceiver` | | A kind's valid items, replaced on every save that touches it. |
| Plan, apply | `Commit` | `plan`, `applied` | A dry run that answers what a change would do, then the change. |
| Config change | `Change`, `Written`, `ConfigChange`, `changed_fields`, `ChangedValue`, `changed_values` | `config`, `changes`, `config.updated`, `changed`, `values` | An item to create, replace or delete, and its record in `config.updated`. `changed` holds the fields an update changed, `values` each one before and after, with a secret field's left null. |
| Save items | `SaveItems`, `InSave` | | A save's items as a kind's check sees them, before they are written. |
| Config action | `ConfigAction` | `action` | `create`, `update` or `delete`. `reset` is only in older events. |
| Validation error | `ValidationError`, `ItemError`, `SaveFieldError` | `errors`, `field` | Why an item is refused, naming the field. |
| Observability | `Observability`, `LogLevel` | `server.log_level`, `server.metrics.enabled` | Logs and metrics. |
| Log level | `LogLevel` | `log_level`, `--log-level` | The lowest level of Bowerbird's own lines written: `debug`, `info`, `warn`, `error` or `fatal`. Not a profile's level. |
| Gauges | `SetGauges`, `ScrapeRecorder`, `<area>::gauges::set` | `/metrics` | Metrics read from the store or memory at each scrape. [metrics.md](../metrics.md). |
| Metrics switch | `ServerSettings::metrics`, `MetricsSettings` | `server.metrics.enabled` | Whether `/metrics` serves; off, it answers 404. |
| Health probe | | `/livez`, `/health` | Unauthenticated liveness and store checks. |
| Memory cache | `MemoryCache` | `memory_cache` | Values kept in the process, lost at a restart. |
| File cache | `FileCache`, `past_the_cache`, `is_past_the_cache` | `file_cache` | Responses fetched from outside, kept on disk by URL until they expire. A call inside `past_the_cache` asks the service and stores its answer. |
| Caches | `Caches` | `cache_stats`, `cache_clear` | Every memory cache and file cache, by name. |
| Cache usage, cache kind | `CacheUsage`, `CacheKind` | `caches[]`, `kind` | One cache's row in `cache_stats`; `memory` or `file`. Not a media kind. |
| HTTP client | `HttpClient` | `http` | The one outbound client. Not a download client. |
| Rate limit | `RateLimit`, `RateLimitKey`, `bowerbird_relay::limit::RateLimit` | `rate_limit`, `calls`, `at_once`, `daily` | How often Bowerbird may call one service. The relay keeps three per source: calls, searches and builds. |
| Proxy | `Tracker::proxy`, `HttpClient::through` | `proxy` | An HTTP proxy one tracker's calls all go through, `http://host:port`. Bowerbird never reads the proxy environment variables. |
| Fixture | `bowerbird_http::testing::scrub`, `SCRUB_RULES` | | A response from an outside service saved for tests: recorded, written by hand, or synthetic, as the README beside it says. A recorded one goes through the scrubber first. |
| Key scan | `bowerbird_http::key_runs`, `KeyRun` | | Finds what looks like a key: runs of 16 or more letters and digits, with at least one of each. It says where and how long, never the value. |
| Client category | | `qbittorrent.category`, `transmission.category`, `deluge.category`, `rtorrent.category` | What the download client files Bowerbird's downloads under: a category in qBittorrent, a label in Transmission, Deluge and rTorrent. Not a category. |
| Path mapping | `PathMapping`, `map_prefix` | `path_mappings`: `path_in_bowerbird` and `path_in_client`, `path_in_jellyfin` or `path_in_plex` | A prefix swap between Bowerbird's paths and an outside service's. |

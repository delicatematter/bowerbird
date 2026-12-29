# Vocabulary

Every concept in Bowerbird has one name, and this page lists them all. Read it before you name a type, a table column, a setting or anything on a page. Without it the same thing gets two names, and a search for one misses the code that uses the other.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/vocabulary-dark.svg">
  <img src="../diagrams/vocabulary-light.svg" alt="A Title may have a Want, and has a Profile and its Parts. The Want's Scope covers Parts. For a Part that is missing or could be better, a Job searches Trackers, takes the best Release that fits the Profile and downloads it. A good Download becomes a media file that stores the Part; a bad one becomes a Refusal.">
</picture>

These are the main nouns. Most other terms describe a part of this path, a state on it, or a setting that changes it.

**To look a term up**, search this page for the word, or for a name you saw in the code. Each row gives the term as prose writes it, its Rust or UI names, its `snake_case` names (tables, columns, JSON fields, operations, settings), and what it means. A blank cell means the obvious form: `Want`, `want`. A row says what the concept is. How it works is in [the notes](README.md) and [BEHAVIORS.md](../../BEHAVIORS.md); what an operation does is in its own description.

**To add a term**, first search here for the word: it may be taken, or the concept may have a name already. Then add one row to the section it belongs to, in the pull request that brings the concept in. Say what it is in one or two sentences, and name anything it could be confused with ("Not a Refusal"). A concept never gets a second name. When a name changes or goes, change or delete its row.

## Case on pages

Text a person reads is in sentence case. A product noun keeps its capital wherever it stands ([ui.md](ui.md)); a word for something outside the product's own model is plain. `ui/scripts/copy-check.mjs` reads both rows, so keep their shape.

| Case | Words |
|---|---|
| Product noun | Adapter, Event, Feed, Job, Level, Library, Media path, Profile, Refusal, Release, Schedule, Secret, Shadow, Tag, Task, Title, Token, Tracker, User, Want, Warning |
| Plain word | client secret, download, download client, episode, file, film, folder, key, log level, metadata source, rule, scan, season, setting, show, state, theme, user name |

## Model

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Id | `WantId`, `bowerbird_core::id`, `made_at` | `id`, `<entity>_id` | What names a stored thing: `<entity>_<17 letters and digits>`, which sorts by when it was made. A thing defined in Config is named by its file. |
| Want | `Want`, `WantId`, `WantDetail`, `ListedWant`, `WantSort`, `want::StateCount` | `want`, `want_id`, `by_state`, `summary` | A Title's one request, kept for its whole life: a Scope, under the Title's Profile. `WantDetail` is what `title_read` serves, `ListedWant` what `title_list_wanted` serves. |
| Change | `engine::Changed` | `change` | What a write changed, in a few words, on its Event and its answer; null when nothing changed. Not a Config change. |
| Not searched | `NotSearched` | `not_searched`, `no_tracker`, `not_loaded`, `not_matched`, `read_only`, `no_place`, `canceled` | Why a Want's Parts cannot be searched now. Only `title_search` answers `canceled`. |
| Unplaceable | `Unplaceable`, `UnplaceableOf`, `NoMediaPath`, `no_media_path_at_all`; UI `NO_MEDIA_PATH_LABEL` | `unplaceable`, `no_media_path` | A Title whose files have nowhere to go: its Media path is read-only, or no Media path takes it. Nothing is added, searched or placed for it. |
| Save (a Title) | `TitleUpdate`, `SavePart`, `SaveRefusal`, `SaveSearch`, `SaveMove`, `SeasonDeletion`, `CanceledDownload`, `SeasonChange` | `title_update`, `seasons_deleted`, `airing` | Everything a person changed on a Title's page, in one call; one refused part refuses it all. Airing: a season not Closed with an episode not out yet. |
| Move to | `Engine::move_title`, `Engine::move_file`, `TitleMoveOutput`, `MoveFile`, `MoveMethod`, `MoveRefused` | `title_move`, `title.moved`, `move`, `rename`, `copy`, `by_rules`, `offered` | A person's ask to move a Title's folder to another Media path, run as one move Task per file. `MoveRefused` lists why it can be refused; its Changed means the files differ from the plan's, not `engine::Changed`. |
| Held | `TitleSummary::held`, `want::IN_LIBRARY` | `held` | A Title with at least one live media file. These are what the Library is. |
| Removed | `Title::removed`, `Known::removed`, `Known::kept` | `removed`, `removed_at`, `title_delete`, `title.removed`, `files_not_found`, On disk | A Title taken out of the Library: hidden from lists, and never taken in again by a scan or an Import. Asking for it again brings it back with the files it left on disk (`kept`, shown as On disk). |
| Title | `Title`, `TitleId`, `TitleSummary`, `PartCounts`, `TitleSort` | `title`, `title_id`, `title_list`, `title_read`, `metadata_at` | The film or show a Want points at, or one a scan adopted. `TitleSummary` is a Title with its `PartCounts`; a Title is Filled once a Metadata source has filled it in (`metadata_at`). |
| Poster | `Title::poster`, `TitleMetadata::poster` | `poster` | The URL of a Title's picture, as the Metadata source gives it. |
| Genre | `Title::genre`, `TitleFacts::genre` | `genre` | A Title's main genre: the first one its Metadata source lists, in the source's own word. |
| Rating | `Rating`, `Title::rating`, `TitleFacts::rating` | `rating` | The score the Metadata source's users give a Title, out of 10 to a tenth. Absent when there is none. |
| Votes | `TitleFacts::votes` | `votes` | How many people rated a Title at the Metadata source. Search ranks by it, as a sign of how well known the Title is. |
| Name languages | `TitleFacts::name_languages` | `name_languages` | How many languages a Title's name is translated into at the Metadata source. It stands in for Votes where the source counts none; it says nothing about audio. |
| Warning | `Warning`, `WarningId`, `WarningKind`, `WarningAnswer`, `WarningDetail`, `warning::Subject`, `warning::Answered` | `warning`, `warning_list`, `warning_get`, `warning_answer`, `warning.raised`, `warning.answered`, `warning.closed` | Something a person should decide, about one Title, Media path, Tracker, source or setting. It stays open until answered or settled, while work carries on. Kinds: `still_wanted`, `file_gone`, `videos_beside`, `scan_refused`, `metadata_unavailable`, `indexer_failing`, `read_only`, `client_unavailable`, `parts_unlisted`, `no_media_path`, `file_incomplete`, `file_longer`, `not_merged`, `tracker_unavailable`, `history_unreadable`, `unknown_key`, `relay_too_old`, `save_path_overlap`, `password_sign_in`, `oidc_allows_no_one`, `setting_needed`, `no_match`, `media_path_full`, `not_imported`, `files_copied`. |
| Described | `title::DESCRIBED`, `want::forget_described`, `event_log::forget_described_before` | | What a Metadata source says of a Title beyond its name: poster, aliases, show type, status, genre, rating, and the facts conditions read. No Event stores it, and Retention drops it from a Title nothing has refreshed in time. |
| Dismissed | `Dismissal`, `Warning::dismissed` | `dismissed`, `warning_dismiss`, `warning.dismissed` | A Warning set aside, with who and when. It leaves the count and the list, but is still open and can be answered. |
| Restored | `Event::WarningRestored` | `undo` on `warning_dismiss`, `warning.restored` | A dismissed Warning a person brought back. |
| Hard error | `HardError`, `HardErrorKind`, `TrackersCause`, `InvalidItem` | `hard_errors` (`system_info`), `download_client`, `media_paths`, `media_path_defaults`, `trackers`, `missing`, `client`, `none_on`, `none_working`, `config_item` | A state in which Bowerbird cannot do its work until a person fixes something: no working download client, Media path, Default or Tracker, or a Config item that does not load. Read from open Warnings and Config, never stored. Not a Warning. |
| Tag | `Tag`, `TagOrigin`, `TitleTag`, `Title::tags`, `Tag::MAX_CHARS`; UI `tagOf` | `tag`, `tags`, `origin`, `title_list_tags`, `tags_added`, `tags_removed`, `title.tags_updated` | A plain lowercase word about a Title (`standup`, `1990s`), with `-` between words. Its origin is `automation`, `added` or `removed`, or in an older store `classifier` or `rule`; not a setting's Origin. |
| List | `List`, `ListId`, `ListSource`, `Lists`, `Readers`, `TitleRecord::lists`, `Identity` | `list`, `list_identity`, `list_id`, `plex_watchlist`, `trakt`, `address`, `list_test`, `list_sync` | A Config item: a list kept elsewhere, whose films and shows become wanted. It only adds. Not a page's list, and not a Feed. [lists.md](lists.md). |
| List Preview | `Counts`, `Sorted`; UI `ListPreviewDialog` | `list_preview`, `known`, `away`, `barred`, `unidentified`, `wanted` | What a List would ask for, counted before it is saved. |
| Kept off lists | `Barred`, `bar` | `list_barred`, `barred` | A Title a Radarr or Sonarr kept its lists from adding: no List asks for it, and a person can. Not Removed. |
| Source list | `SourceList`, `ListLeftOut`, `BringLists` | `lists`, `left_out`, `their_kind`, `reads`, `needs_key`, `radarr_lists`, `sonarr_lists` | A list Radarr or Sonarr adds from, as the List it becomes, or why it stays there. |
| Condition | `Condition`, `RuleFact`, `RuleMatch`, `TagFact` | `conditions`, `fact`, `test`, `values`, `add_facts` | A test of what the source says of a Title, of its Lists or of its Tags, in the form of an Automation or a rule of names. Not a Placement rule, and not a Rule. |
| Automation | `Automation`, `AutomationId`, `AutomationForm`, `Step`, `SHIPPED`, `LastRun`, `automation::fire` | `automation`, `automation_list`, `automation_check`, `last_run`, `automation_failed` | A Config item: one or more Triggers, and a form or a Script that says what to do at each. |
| Trigger | `Trigger` | `trigger`, `triggers`, `title.requested`, `title.identified`, `title.metadata_refreshed`, `title.matched`, `title.download_started`, `title.download_stalled`, `title.placed`, `title.enumerated`, `season.enumerated` | A step an Automation runs at. `title.metadata_refreshed` is no Event, and not the Task `title.refresh`. |
| Webhook | `Webhook`, `WebhookId`, `WebhookBody`, `WebhookRequest`, `Action::WebhookSend`, `DueWebhook`, `Webhooks` | `webhook`, `webhook_`, `webhook_send`, `webhook.send`, `webhook_failed` | One signed request an Automation sends to its URL. |
| Webhook key | `WebhookKey`, `PublicKey` | `webhook.signing_key`, `webhook_key_get`, `webhook_key_rotate`, `x-bb-sig`, `kid` | The ECDSA key every webhook is signed with, a Secret, and the public half a receiver checks with. Not the Signing key of Sessions. |
| Test event | `Sample`, `SampleOutcome`, `samples` | `events`, `title_ids` | A made-up event an Automation is tried on before a save. Nothing is done for real. |
| Enumerate | `ScheduleName::Enumerate`, `enumerate::enumerate`, `EnumerateSteps` | `enumerate` | The Schedule that runs Automations on every Title and season in turn. Not a Library scan: it reads no disk. |
| Cleanup mark | `cleanup::mark`, `Pending`, `CleanupState`, `Action::CleanupMark` | `cleanup`, `cleanup_mark`, `cleanup_list`, `marked_at`, `title.cleanup_marked`, `season.cleanup_marked` | What an Automation sets on a film, a show or a season it finds no longer needed. It deletes nothing. |
| Approval | `cleanup::approve`, `cleanup::approve_older`, `AutoApproveSettings` | `cleanup_approve`, `approved_at`, `approves_at`, `cleanup.auto_approve`, `title.cleanup_approved`, `season.cleanup_approved` | A person's or the timer's yes to a Cleanup mark. |
| Keep | `cleanup::set_keep`, `SavePart::Keep` | `keep`, `seasons_kept`, `seasons_not_kept`, `title.kept`, `title.keep_removed`, `season.kept`, `season.keep_removed` | A person's word that a film, a show or a season is never cleaned up. Not Locked, which is about better files. |
| Source Automation | `SourceAutomation`, `RuleLeftOut`, `source_automation::rules` | `automations`, `left_out` | A rule Radarr or Sonarr gives its tags by, as an Automation to bring in, or why it stays there. |
| Source name | `SourceName`, `SourceNameKind`, `NameLeftOut`, `source_name::names` | `names`, `without`, `other_ids`, `fixed`, `left_out` | A name setting of Radarr or Sonarr, as a Name format to bring in, or why it stays there. |
| Held Tags | `tag::hold`, `TitleRecord::tags_held` | | The Tags of a Title that rules saved for new Titles only leave as they are. |
| Alias | `Title::aliases`, `TitleMetadata::aliases` | `aliases` | Another name a Title is known by, in Latin script. A Release under any of them is the Title's. |
| Language name | `LanguageName`, `Title::language_names`, `TitleMetadata::language_names`, `Title::names_counted`, `Languages::counts_name` | `language_names` | An Alias or translation with the language its source gives it. `matching.refuse_names_in_other_languages` decides which of them count. |
| Qualifier | `title::split_qualifier`, `title::without_year`, `title::name_and_year`; UI `withoutYear`, `nameAndYear` | | The year or country in brackets that tells same-named Titles apart ("Copper Street (US)"). A Release may leave it out, but may not give another. |
| Part | `Part`, `PartId` | `part`, `part_id` | One thing to acquire: the film itself, or one episode. |
| Kind | `Kind` | `kind` | What sort of media a Title is, `film` or `show`. It decides how names are parsed and files are named. |
| Season | `PartGroup`, `DatedPart`, `TitleSeason` | `season`, `seasons` | The season number on a show's Part; `0` holds specials. `TitleSeason` is one in `title_read`. |
| Year season | `engine::by_year`, `bowerbird_profiles::parser::YEARS` | | A Season numbered by its year (1900 or later), such as `S1933`. It is searched whole, even for one episode, since Releases give no episode number. |
| Number | | `number`, `numbers` | A Part's place within its season (the `05` of `S02E05`). |
| Part number | `PartNumber` | `{season, number}` | Where a Part of a show sits, e.g. S01E04, before the Part exists. |
| Scope | `Scope` | `scope` | Which Parts of a Title a Want covers: a Selection, `future` and `specials`. Parts outside it are `skipped`. |
| Selection | `Selection` | `selection` | The Parts known now that a Scope takes: `"all"`, or whole seasons and `seasonless` (Parts in no season). Never single episodes. |
| Future | `Scope::future` | `future` | Whether Parts announced later join a Want's Scope. The show page calls it "New episodes". |
| Specials | `Scope::specials` | `specials` | Whether season 0 joins `"all"` and `future`. |
| Announced | `Announced` | | When a Part became known: `Before` (the Selection decides), `Later` (Future decides) or `First` (a show's first list of episodes, where either decides). |
| Held scope | `WantRecord::held_scope`, `want::held_scope`, `want::is_held_scope` | `held_scope` | A Want's Scope made from the seasons its Title holds whole, not set by a person since. Setting a whole Scope clears it; a Widen keeps it. |
| Left out | `decide::LeftOut` (`ByHand`, `ByNobody`) | | A `skipped` Part outside its Want's Scope: by nobody under a Held scope, else by hand. A Part left out by hand keeps a pack that holds it out of an upgrade. |
| Re-scope | `Rescoped`, `PartChange` | `title_update`, `title.scope_updated`, `unskipped`, `skipped` | Setting a Want's Scope: Parts move between `skipped` and their real state. |
| Profile | `Profile`, `ProfileId` | `profile`, `profile_id`, `warnings` | Named quality preferences on a Title: Levels, best first, and a `tolerance`. [choosing.md](choosing.md). |
| Level | `Level`, `LevelResolution`, `Fit`, `Level::takes_largest` | `levels[]`, `level`, `largest` | One rung of a Profile: a resolution and a range of Rates, `min` and `max`, with an optional `target`. Counted from 0 in code, and from 1 where it is shown: Priority 1 on a page (design rule 71), `Level 1` in the API. A held file that takes none is below every Level: Below on a page, `level` null in the API. |
| Remux only | `Level::remux_only`, `Quality::is_remux_or_disc` | `remux_only` | A Level that takes only a Release whose name says Remux or full disc. A held file meets it when its stored source is one of those. |
| On target | `Fit::on_target`, `CompiledProfile::off_target` | `on_target`, `off_target`, band | Within the Profile's `tolerance` of its Level's target. It decides when a Want is done. |
| Wait for better | `ScoringSettings::wait_for_better`, `Engine::wait_for_better` | `scoring.wait_for_better` | How long Bowerbird collects before it chooses, counted from when the first better Release a Feed brought was published. A search chooses at once. |
| Choosing | `Job::choosing`, `Job::choose_at`, `job::Collected`, `WantDetail::choosing`, `Choosing`, `CollectedRelease`, `StepDetail::Choosing` | `choosing`, `choose_at`, `collected_release`, `collected`, `indexers`, `rate` | A Job whose Feed brought something better than what is held: it collects Releases until `choose_at`, then picks one. Its stored step detail keeps the older name `collecting`. |
| Unsearched, Unchosen, Chosen | `decide::Holder`, `job::holders`, `job::unsearched_beside`, `job::take_from`, `StepDetail::TakenOver`, `JobTakenOver` | `step aside`, `taken_over` | How firmly a running Job holds a Part. Unsearched: its search has not run. Unchosen: it has not decided, so another Job's season pack or a pick may take the Part. Chosen: it has decided, and only a Choose may take it. |
| Running time | `Running`, `PartMetadata::running_minutes`, `Measured` | `running`, `running_minutes` | How long a Part runs, or a held file's own length from its container. Sizes are measured per hour of it. |
| Tolerance | `Profile::tolerance` | `tolerance` | How far from the target still counts as On target, as a share of it. The range it spans is the band. |
| Library | `Library`, `LibraryId` | `library` | The one catalog of everything Bowerbird holds, and its Config item `config/library/library.yaml`. |
| Library config | `LibraryConfig` | | The Library as Config holds it now, with the Own folders no Media path may overlap. Not the Library's Config item. |
| Locked | `Title::locked`, `want::set_locked_in`, `want::locked_chosen`, `want::kept_as_is_of_titles`, `want::is_kept_as_is` (a pick or Locked) | `locked`, `locked_chosen`; stored as `never_upgrade`, `never_upgrade_chosen` | A Title that gets no upgrades. Only missing files are searched for. BEHAVIORS.md 2.10 is the definition. Stored under the older `never_upgrade` keys. |
| Media path | `MediaPath`, `MediaPathId`, `MediaPathTitles` | `media_paths`, `media_path_id` | A place on disk the Library spans. The Library lists them in order, and a Title is under the one the Media path choice gives it. |
| Download folder | `MediaPath::own_download_folder` | `download_folder`, `download_folder_list` | Where the downloads for one Media path are saved, as Bowerbird sees it. Each Media path must have one. |
| Loaded (Media path) | `Absent`, `absent`, `Looks`, `NotLoaded`, `MediaPaths::absent`, `Located::absent` | `not_loaded`, `absent`, `files_absent` | A Media path whose folder reads and holds one of the media files recorded there, or has none recorded. One not loaded is `Absent` in the code: its disk may not be mounted. Nothing in it is written, removed or counted gone, and nothing new is downloaded for it. |
| Placement rule | `PlacementRule` | `search_for`, `kind`, `tags` | A Kind and Tags a Title must all have to match. A Tracker's `search_for` is a list of them. Not a Placement, and not a Rule. |
| Default (Media path) | `Library::default_for`, `Library::missing_defaults`, `MediaPathReason::Default`; UI `lastFor` | `default_for`, `default` | The last Media path in the order that takes a Kind: it takes what no Tag before it does. Pages say Any. No setting names it. Not the New Want Profile, which pages also call Default. |
| Media path choice | `media_path_choice::choose`, `MediaPathChoice`, `MediaPathReason`, `TitleMediaPaths`, `MediaPathOffer` | `title_explain_placement`, `matches`, `tags`, `reason`, `media_paths` | Which Media path a Title's files go to: where they already are, else the pick, else the first that takes its Kind and whose Tags it has, else the Default for its Kind. |
| By rules (trace) | `media_path_choice::by_rules`, `ByRules`, `PlacementStep`, `PlacementVerdict`, `Landing`, `LandsBy` | `by_rules`, `steps`, `verdict` (`takes`, `lacks`, `not_reached`), `default`, `lands` (`tag`, `kind`, `default`), `folder` | The Media path choice for a new Title, step by step: each Media path that takes its Kind in order, then the Default. |
| Media file | `MediaFile`, `MediaFileId`, `Header` | `media_file`, `media_file_id`, `running_seconds`, `width`, `height`, `headers_read`, `tracks`, `color_stated`, `read_failed`, `hdr_unread`, `site_id`, `torrent_name` | A file in a Media path that stores a Part, with what its headers said when last read. `hdr_unread`: whether it has HDR is not known. `site_id`: its Tracker's own id for the Release it came from. |
| Recognized | `Recognized`, `RecognizedBy`, `media_file::recognize`, `HeldAs`, `same_file.rs`; `RECOGNIZED_BY` (UI) | `recognized`, `by`, `size`, `file_list` | The Release an adopted file is, told by its exact length: against a listing's `size`, or a video in a torrent's `file_list`. With no `by`, the Release Radarr or Sonarr grabbed it as (`media_file::fill_grabbed`), and `indexer_id` is empty when its Tracker is not here. Never what a Job recorded. |
| File list | `FileLists`, `Engine::read_file_lists`; table `release_file_list` | | The paths and lengths in a Release's torrent, read once and kept as long as its Title. A Release chosen over a file is judged again by it (`Engine::judged_by_list`). |
| Judged size | `MediaFile::judged_bytes` | `judged_bytes` | What a Level measures a media file by: a placed file's share of its Release's size, or an adopted file's own bytes. |
| Piece | `Piece` | `piece` | One file of a film stored in several (`cd1`, `cd2`). An episode in pieces is refused, and so is one disc alone unless it runs the whole listed length. |
| Tracker | `Tracker`, `IndexerId` | `tracker`, `indexer_id`, `name` | One site as configured: its Adapter, Secrets, Rate limit, Seeding rule and any Proxy. `enabled: false` switches it off. The older word stays in `indexer_id`, the Warning kind `indexer_failing` and the metric names. |
| Hit and run threshold | `Tracker::hit_and_run_threshold`, `Adapter::hit_and_run_threshold`, `MustFinish`, `HitAndRuns` | `hit_and_run_threshold`, `hit_and_run` | The share of a whole torrent from which Bowerbird never cancels its Download for a better Release, since the site likely counts that a hit and run. |
| Title flag | `TitleFlag`, `TitleRecord::flags`, `want::flagged` | `flags`, `search_again` | A mark Bowerbird keeps on a Title's Parts for its own later work. `search_again`: a better Release came while a Download had to finish, its Profile rules the running one out, or something was passed over while its Media path was not loaded. |
| Used for | `Tracker::used_for`, `IndexerProtocol::used_for`, `kinds_used_for` | `search_for`, `used_for` (an `adapter_list` entry) | The Titles a Tracker is searched for and chosen from, as Placement rules. With none, every Kind its Adapter searches. |
| Tracker points | `Tracker::points`, `TrackerOrder`, `TrackerOrderOf`, `Provenance` (each side's Tracker and number) | `film_points`, `show_points`, `tracker` (score part) | A Tracker's number for films and its number for shows, signed, 0 unless set. It adds to the Score of each Release the Tracker lists, and of each file it gave. |
| Passed over | `FeedReject::passed_over` | `passed_over` | A Feed's Release for a Title its Tracker is not used for. It is never judged, and is kept so Compare reads it as ruled out. |
| Prowlarr connection | `ProwlarrSettings`, `Prowlarr`, `Refreshed` | `prowlarr` (the settings section, and a Tracker's number there), `prowlarr.url`, `prowlarr.api_key`, `prowlarr_test`, `prowlarr_sync`, `prowlarr_saved` | A person's own Prowlarr, whose sites are Trackers here. `prowlarr_test` takes an unsaved `url` and `api_key` too. Pages say site for what Prowlarr calls an indexer. [indexers.md](indexers.md#a-prowlarrs-sites-are-ordinary-trackers). |
| Indexer | `Indexers` | | The service inside Bowerbird that asks a Tracker for Releases and follows its Feed. The word is never shown on a page. |
| Release | `Release` | `release` | One offering a Tracker lists. It may hold several Parts. |
| Rank | `Rank`, `Rank::collected`, `DecidedBy`, `ChosenWhy` | `decided_by`, `why` (`title.matched`) | How Decide orders the Releases it may take, best first: Score, then size, Revision and seeders. |
| Scoring | `Scoring`, `ScoringSettings`, `ScoringOf`, `Point`, `CompiledProfile::with_scoring` | `scoring`, `level`, `full_season`, `upscaled`, `recorded_from_tv`, `hdr`, `dolby_vision`, `hdr10_plus`, `on_target` | The signed number each row of a Score adds, one scale for every Profile. 0 turns a row off. |
| Score | `Score`, `ScorePart`, `CompiledProfile::score`, `Score::replaces` | `score` (`total`, `parts[]` of `point`, `language`, `points`), `next_score` | The plain sum of the points that apply to a Release or a held file. The higher ranks first. It replaces a held file when it is higher by the Upgrade threshold, or at all from a higher Level. |
| Upgrade threshold | `Scoring::upgrade_threshold` | `scoring.films_upgrade_threshold`, `scoring.shows_upgrade_threshold`, `min_increase` (a Comparison's) | How much higher a Release's Score must be than the held file's to replace it. One number per Kind, 200 unless set, at least 1. |
| Prefer HDR | `Level::prefer_hdr`, `Fit::hdr_preferred` | `prefer_hdr` | A Level's option: HDR points count only at such a Level. HDR is never required. |
| HDR base | `Hdr::facts` | `hdr10_plus` (points) | The layer that plays without Dolby Vision: HDR10, HDR10+ or HLG. |
| HDR from | `HdrFrom`, `Quality::hdr_from`, `Quality::as_file`, `Parser::parse_file` | `hdr_from` | Where a Release's HDR was read: `name` (it says so) or `source` (a 2160p Blu-ray that does not mention HDR reads HDR10). A file's HDR comes from its headers instead. |
| Capture | `rank::capture` | `recorded_from_tv` (points) | A Release recorded from TV (HDTV, PDTV, DSR, SDTV). An unknown source is not one. |
| Upscaled | `Quality::upscaled`, `Facts::upscaled` | `upscaled` (quality, points) | A Release whose name says its picture was upscaled, or a held file that came from one. It keeps its Level and scores `upscaled`. |
| Release id | `ReleaseId`, `ReleaseId::with_site_id` | `release_id` | A Release's stable id, a hash of its Tracker's id, its name and its Site id. |
| Download | | `download`, `release_name` (`download_list`) | A Release handed to a download client. Pages name it by its Release's name; `name` is the client's. |
| Job | `Job`, `JobId`, `JobSummary`, `Placed` | `job`, `job_id`, `job_part` | One attempt to get Parts through the Stages. `JobSummary` is what `job_list` serves. |
| Task | `Task`, `TaskId`, `TaskChange`, `AddedChange` (`task_add`'s, no bulk kind but `title.search`), `TaskState`, `TaskAdded`, `TaskHandler` (bulk: `MediaPathScanTask`, `TitleLookupTask`, `TitleRefreshTask`, `TitleSearchTask`, `TitlePreviewTask`), `Engine::add_tasks`, `Engine::queuing`, `Engine::run_tasks`; UI `TaskBar` | `task`, `task_id`, `task_add`, `task_list`, `task_cancel`, `task_run`, `kind`, `last_alive_at`, `not_before`, `run_now`, `background`, `without_background`, `queued`, `running`, `done`, `failed`, `canceled`, `run`, `task_counts`, `task_title_counts`, `titles` (`task_list`), `searching`, `plan` and `searches` (`task_add`) | One change to one Title from a queued list: a Profile (`title.set_profile`), Locked (`title.set_locked`), a removal (`title.remove`), a file's move (`file.move`) or a Library Doctor mark (`file.replace`, `file.ignore`). Or bulk work Bowerbird queues (`bulk`): `media_path.scan`, `title.lookup`, `title.refresh`, `title.search`, `title.search_missing`, `title.preview`. `not_before` is the earliest time it starts, and `run_now` puts it first. `background` marks Bowerbird's own upkeep, which no page shows. Not a Job. [tasks.md](tasks.md). |
| Offered | `JobRow::fed` | `job.offered`, `job.found_by` | Releases a Job judges instead of searching: a Feed's, or those another Job found (`found_by`). Only a Feed's wait before choosing. |
| From feed | `JobRecord::from_feed`, `JobRow::unsearched` | `job.from_feed` | Releases a Feed brought a Job that has still to search. The Job judges them with what its search finds. |
| Fold | `Job::searches` | `searches` | A failed Job that chose nothing takes the place of the same failed Job before it. `searches` counts them. |
| Searched at | `WantDetail::searched_at`, `want::set_searched` | `part.searched_at`, `searched_at` | When a Job last asked the Trackers for a Part, or took a Feed's Releases for it. |
| Last attempt | `Attempt`, `AttemptOutcome`, `WantDetail::last_attempt` | `last_attempt`, `outcome`, `shadowed`, `none_fit`, `nothing_found_yet`, `canceled`, `several`, `refused`, `unanswered` | A Want's last search, or its Match attempt while unmatched, with what came of it in one word. A Title's page shows the word and the time, Wants only the time. |
| Job outcome | `JobOutcome`, `Missed::outcome`, `want::ended_outcome` | `outcome`, `nothing_found`, `none_fit`, `canceled`, `failed` | What a failed Job came to. `nothing_found`: Trackers answered and listed nothing. `none_fit`: they listed Releases, none taken. `canceled`: a person stopped it. `failed`: anything else. Not the Job state `canceled`. |
| Search at | `WantDetail::search_at`, `want::SearchAtOf`, `Engine::search_starts` | `search_at` | When the next search for one of a Want's Parts should start, foreseen from the worker's queues. |
| Step | | `step` | One plugin invocation within a Stage. |
| Step result | `StepResult`, `StepResultId` | `step_result` | The recorded outcome and reason of one Step. |
| Comparison | `Comparison`, `ComparisonReason`, `Facts`, `Fact`, `HdrSeen`, `Target`, `words::comparison_line`, `words::fact_cell`; `comparisonWords`, `reasonWords`, `factCell`, `differenceCell`, `litFact`, `Comparisons`, `FactTable` (`ui/src/comparison.tsx`) | `compared`, `reason`, `better`, `decided`, `held`, `release`, `held.target`, `release.target`, `over_max`, `parts`, `bytes_per_hour_up_to`, `incomplete`, `min_increase` | A Release held against a file it would replace: both sides' facts and the one Reason that decided. Reasons: `held_pre_release`, `held_no_level`, `held_incomplete`, `level_up`, `level_down`, `language_unlisted`, `language_up`, `language_down`, `score_up`, `score_short`, `done`, `file_shared`, `picked`, `locked`, `same_file`, `maybe_same_file`. A held file's HDR not read yet is `unread`. A file below every Level has no `level` and reads Below; `over_max` is the max of its Level when its size is over it. |
| File comparison | `FileComparison`, `FileFacts`, `FileFact`, `StepDetail::FileCompared`; `FileCompared` (`ui/src/comparison.tsx`) | `compared`, `file_compared`, `decided`, `held`, `new`, `running_seconds`, `audio`, `resolution`, `bytes_per_hour` | A video refused after download held against the file it would replace, both read from their headers. Made for a `wrong_language`, `other_length`, `no_audio` or `sample` Refusal. |
| Step detail | `StepDetail`, `DiskFault`, `RuledOut`, `DecidedBy`, `JobRefusal` | `detail`, `searched`, `judged`, `chosen`, `collecting`, `missed`, `needs_help`, `file_compared`, `not_placed`, `ruled_out`, `ruled_out_words`, `decided_by`, `refusals`, `running_assumed`, `largest`, `canceled`, `bytes`, `published_at`, `category_language`, `category`, `ids` | The typed facts of a Search or Decide step result, or of a person's cancel. A judged Release keeps enough of them for `release_rank` to rank it again. |
| Missed | `Missed`, `MissCause`, `BestMissed`, `WantDetail::missed` | `missed`, `asked`, `causes`, `best`, `lacked`, `held`, `unsearched`, `unsure`, `lead`, `terms`, `outcome` | What a Decide that took nothing saw, and why, with its Job outcome. |
| Best seen | `BestSeen`, `WantDetail::best_seen`, `want::with_best_seen` | `best_seen`, `why`, `indexers` | With nothing held, the closest Release of a film's last Missed, or of each season's, with the Trackers that offered it. |

## Kinds

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Film | `Kind::Film` | `film` | A Title that is one Part. |
| Numbering Tag | `Numbering::tag`, `Tag::is_numbering` | `daily`, `anime` | A Tag that sets a show's Numbering: `daily` by air date, `anime` by Absolute number too. It does nothing on a film. |
| Numbering | `Numbering`, `Title::numbering` | | How a show's Parts are searched and matched, from its Tags: by air date, by Absolute number, or by season and number. |
| Show | `Kind::Show`, `Kind::is_show` | `show` | A Title whose Parts are episodes. Never `series`. |
| Episode | | `episode` | Prose for a Part of a show. |

## Want lifecycle

A Title has at most one Want, kept for the Title's whole life: never deleted, never replaced. Done and Canceled are not stored as a state; they are read from the Want (`WantState::of`).

| Step | Meaning |
|---|---|
| Ask | `title_create`, Event `title.requested`: the first ask for a Title makes its Want. |
| Widen | `want::widen`, `Scope::widened`: asking again makes the Want's Scope the union of the old and the asked, and reopens it. `title_set_pick` answers the episodes a pick added as `widened`. |
| Matched | `Want::matched`: a Metadata source confirmed the Title and added its Parts. A Title with no id is never matched. |
| Needs a match | `Title::needs_pick`: several of the source's Titles fit, or only a Near match its files contradict. A person settles it by naming an id. |
| Near match | `Pick::Near`: the only result that agrees with a Title's name, and only by a dropped suffix, an alias or a year off. |
| Namesakes | `Title::namesakes`, `Namesakes`: a Title's place among those with the same Kind, name and year. Any but the first gets its id in its folder's name. |
| Same-named | `want::same_named`, `Candidate::same_named`, the Rule `same_named`: other Titles of the same Kind that share a release name, whatever their year. A Release that fits both is taken for neither, unless a person picks it. |
| Progress | `WantProgress`, `PartActivity`: a Want's Parts in Scope by state, counted when read. |
| State | `WantState`: the one word a Want reads as; see [Want states](#want-states). |
| New Want Profile | `UserRecord.new_want_profile_id`, `bowerbird_auth::new_want_profile`, `Nudge::NewWantProfile`: a user's Profile for a new Want, the last one `new_want_profile_set` named. Pages call it Default; its row on the Tuner is `profiles.default`. |
| Fulfilled | `WantProgress::done`, `done_want!`, `want::is_done`, `want::available_done`, `want::refreshed_shows`, `Wanted.done`, `WantRecord.done_at`, Event `title.completed`: the Scope is closed and every Part that counts is held, whatever its quality. Such a Want reads `available`, or `off_target` while a held file is off its Level's target. A state, not a deletion. |
| Cancel | `title_cancel`, Event `title.request_canceled`: the Scope becomes empty (`Scope::nothing`) and the Want reads Canceled. The old Scope is kept (`WantRecord::canceled_scope`), so Ask again (`WantDetail::ask_again`) can set it back. |
| Open | `open_want!`, `want::is_open`: neither done nor canceled. This is what the metrics, Retention, the match loop and the Wants page's Open tab read. |

## Matching

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Match | `bowerbird_metadata::find`, `find_for_adopted`, `want::match_adopted`, `want::rematch` | `match_ids` (`title_update`), `title_refresh`, `title.identified` | A Metadata source filling in a Title and adding its Parts, or a person moving a Title to another entry. Not the Matcher. |
| First lookup | `TitleLookupTask`, `want::ToLookUp`, `Engine::queue_lookups` | `title.lookup`, `match_at` | The Task that matches a Title not matched yet: one per Title until it is matched or needs a pick. |
| Lookup | `MetadataSource::lookup` | `metadata_lookup` | Fetching one Title with its Parts from the source by id, storing nothing. |
| Slug | `MetadataSource::tvdb_id_by_slug` | | TheTVDB's name for a show in its site links (`thetvdb.com/series/<slug>`). One call turns it into an id, and no Title stores it. |
| Known | `Known`, `want::KnownTitle` | `known` | A search candidate that is already a Title. |
| Local search | crate `bowerbird-metadata`, module `local` | `metadata_search` with `local: true` | What Bowerbird already knows by a name, without asking the source. |
| Searched cache | Memory cache `searched_titles` | | The source's search answers, kept for Local search. |
| Folder id | `bowerbird_library::folder_id` | | An id in a folder's name, as `[tmdbid-1]`. It names the Title outright. |
| Match attempt | `MatchAttempt`, `MatchAttemptRecord::not_found_in_row`, `NoMatch::refused`, `warning::NO_MATCH_AFTER` | `match_attempt`, `match_attempt_list`, `not_found`, `refused_until`, `ids_tried`, `no_match`, `match_refused` | The last failed try to match a Title, with the candidates to pick from. A Want's third No match in a row raises its `no_match` Warning. `match_refused`: the store refused the match, because another Want holds that Title or it is kept apart. |
| Refresh | `want::refresh_title`, `Event::TitleMetadataRefreshed` | `title_refresh`, `refreshing`, `title.metadata_refreshed` | Asking the source again for a matched Title: new Parts, changed dates, name, Tags and poster. It also runs by age, from five months old. |
| Merge | `want::merge_holders`, `want::match_adopted`, `want::settle_moved` | `merged` (a `title.match_updated`) | A match or Refresh moving one Title's Parts and files onto another with the same id, and dropping the empty one. When merging could lose something, both stay and a `not_merged` Warning names them. |

## Want states

Rust `WantState`, field `state` of a Want, and `want_state` on a Title and on a search result. It is read, never stored: the first state below that holds, except that Canceled is tried first. The Wants page sorts by this order (`WantState::rank`), and a show reads as its most urgent Part.

- `title_list_wanted` leaves out `available`, `off_target` and `canceled` unless its `states` names them.
- A held Title whose Want is canceled reads what it holds instead (`WantState::of_title`).
- Pages show both `available` and `off_target` as In Library.
- No Tracker, Not loaded, Read-only and No place are served but never logged. Events keep the stored word ([wants.md](wants.md)).
- While a Job runs, a Part shows its Stage's word.

| State | snake_case | When |
|---|---|---|
| Needs a match | `needs_pick` | Several entries fit, or only a Near match its files contradict. A person picks. |
| Not merged | `not_merged` | Not matched, and its match was kept apart from another Title, so a person decides (`WantFacts::not_merged`). |
| Looking up | `not_matched` | No Metadata source has confirmed it yet. Once a look-up ended, `look_up` gives its outcome, which shows in its place. Never worded Not matched, which is too close to No match. |
| Error | `error` | The client stopped a Part's Download, or a held file's upgrade, on its own error. Read before Client down. |
| Client down | `client_down` | A Part or an upgrade is queued or downloading while the `client_unavailable` Warning is open, in any Client state but `error`. |
| No Tracker | `no_tracker` | It has something to search, and no Tracker is on and used for it. |
| Not loaded | `not_loaded` | It has something to search or a complete Download to place, and its Media path is not loaded. |
| Read-only | `read_only` | It has something to search and its Media path is read-only. |
| No place | `no_place` | It has something to search or a complete Download to place, and no Media path takes it. |
| Stalled | `stalled` | A Download of a Part or an upgrade is Stuck, stalled. |
| Not started | `not_started` | A Download of a Part or an upgrade is Stuck, not started. |
| Paused | `paused` | A Download of a Part or an upgrade is paused in the client. |
| Downloading | `downloading` | A Part or an upgrade is downloading. |
| Queued | `queued` | No Part is downloading, and a Release is taken but not downloading yet. |
| Moving… | `processing` | A Part or an upgrade is processing, or its Download is complete. |
| Choosing | `choosing` | A Job is choosing for a Part. |
| Searching | `searching` | A Part is searching. |
| Missing | `missing` | A Part is missing. |
| Not out yet | `unreleased` | Everything out is held, and a Part is not out yet or the show lists no episode yet. |
| Ongoing | `may_return` | Everything is held, and the Scope is not Closed. |
| In Library | `off_target` | Fulfilled, and a held file that counts is off its Level's target (`WantProgress::off_target`, `Judged::OffTarget`). Still searched for. Called Off target where the two must be told apart. |
| In Library | `available` | Fulfilled, and no held file is off target. A running upgrade shows its own word, and the Want stays done (`WantState::done`). |
| Canceled | `canceled` | The Scope is empty. |

Words the states rest on:

- **Closed** (`Scope::closed`, `want::season_closed`): nothing more can come into a Scope. A season is Closed once the show has ended or, except for season 0, once a later season is listed.
- **Asked** (`PartRecord::asked`, `want::asked`, `want::rematch`): a missing Part someone just asked for, or whose Title's match changed, that no search has started for since. The worker searches it at once. Not `Missed::asked`, a count of Trackers.
- **Dropped** (`PartRecord::dropped`): a numbered Part the source no longer lists. It counts toward done only with a file, and no search takes it.
- **Something to search**: a Part choosing, searching or missing, or a held file that is off target or, while the Want is not fulfilled, wants better.
- **Good enough** (`Judged`, `want::JudgedOf`): a held file at the Profile's top Level, and on its target where it has one. Otherwise it wants better (`wants_better`, `Looking`). Wanting better does not keep a Want open.
- **Wants better reason** (`WantsBetterReason`, `WantProgress::wants_better_reason`, `Judged::reason`, `want::wanting_better_titles`): why a held file is not good enough, `below_top_level`, else `off_target`. Older Events also hold `language_standing`. None means Bowerbird looks for nothing better.

## Part states

Rust `PartState`, column `state`.

| State | Meaning |
|---|---|
| `unreleased` | Not out yet. |
| `missing` | Out, wanted, no file. While a running Job holds its Download it is served `downloading` (`PartActivity::new`). |
| `searching` | Asking the Trackers. |
| `downloading` | Release grabbed, in the download client. |
| `processing` | Unpack, verify, match, place. |
| `available` | In the Library. |
| `skipped` | Outside the Want's Scope, or its file is gone. The Library reads one with a live file as `available` (`want::held_state`). |

**Out** (`part::is_out`, `part::out_day`, `ReleaseDates::out_day`, `ReleaseDates::film_year`, `out_date`, `out_dates`, `released`): a Part is out once Releases of it can exist.

- A film: from its earliest cinema, digital or physical date. With no date, from 1 January after its year. With no year either, never.
- An episode: from the day after its air date (UTC). With no date, when a later episode of its season is out.
- A Title: once every Part is out and, for a show, the show has ended.

A Want's `released` is the nearest out day of its Parts in Scope; its `out_date` looks only at those not out yet.

## Job states

Rust `JobState`, column `state`.

| State | Meaning |
|---|---|
| `running` | Not done; the worker picks it up, also after a restart. |
| `succeeded` | Every Part it holds that is still wanted is in the Library. |
| `failed` | Ended without some of its Parts. The last step result says why, and its Job outcome what it came to. |
| `canceled` | Stopped between Steps: nothing it holds is wanted any more, or another Job took it all. |

**Job words** (`jobWord`): the one word a page shows for a Job.

| Job | Word |
|---|---|
| `running` | Its Stage's Want state: Searching, Choosing, Moving…, or Moving in Move. In Fetch, its Download's word. On Activity, Would take while it holds a Shadow choice |
| `succeeded` | In Library; Moved in Move |
| `failed`, outcome `canceled` | Canceled, then who canceled |
| `failed`, outcome `nothing_found` | Nothing found |
| `failed`, outcome `none_fit` | None fits |
| `failed`, otherwise | Failed |
| `canceled`, its Parts taken by another Job (`taken_over`) | Taken over, then who picked when a pick took them |
| `canceled` | Canceled |

A Release a Job gave up on reads Refused on every page, never "given up" or "failed".

**Download words** (`downloadState`, `STATES` in `states.ts`): the one word every page shows for a running Download, the first that holds. The Want reads the same word. The client's own word (`message`) sits behind the Download's question mark and is never shown as the state.

| Download | Word |
|---|---|
| `stopping` | Stopping |
| `checking` | Checking |
| `queued` | Queued |
| `stuck`, `not_started` | Not started |
| `stuck`, `stalled` | Stalled |
| `downloading` | Downloading |
| `paused` | Paused |
| `error` | Error |
| `completed` | Moving… while its Job places it (`isMoving`), Seeding while it seeds for its Job, else Downloaded |

A Stuck Download's word reads with its span: "Stalled for 3 days". An old figure reads with its age: "reported 26 secs ago".

**Disk faults** (`DiskFault`, `Engine::disk_fault_line`): why a file could not be put in place. The system's own text is in the step's `not_placed` detail.

| Fault | Line |
|---|---|
| `disk_full` | no space left on Media path films; before a download starts: no room on Media path films: needs 20 GB, has 12 GB |
| `read_only` | Bowerbird cannot write to Media path films |
| `no_permission` | no permission to put the file on Media path films |
| `disk_error` | the file could not be put on Media path films |

**Miss reasons** (`RuledOut::words`, `RuledOut::short`, `Unmet::short`, `Missed::lead`; `missedLead`, `MissedWords`, `dotJoined` in the UI): why a search took nothing, in the same words on every page and in `title_read`. A count leads each group: "12 meeting no Level of the Profile, 4 in other languages". The closest Release follows: "closest: WEB-DL 2160p, no Level for 2160p". The pill is the short form.

| Reason | After a count | Pill |
|---|---|---|
| `parts` | for other episodes | Other episodes |
| `left_out` | season packs hold episodes left out ("1 season pack holds …") | Left out |
| `refused` | already refused | Refused |
| `no_level` | meeting no Level of the Profile | Outside the Profile; a size miss: Too big for its Level, Too small for its Level |
| `not_upgrade` | no better than the existing file | Not better |
| `one_missing` | season packs, 1 episode missing | 1 episode missing |
| `narrower` | packs of several seasons, a narrower one first | Narrower one |
| `unsure` | with unclear episode numbers | Unsure |
| `rules`, `title_match` | for another show or film | Other Title |
| `rules`, `languages` | in other languages | Other language |

- A last search reads Taken, None fits or Failed (`AttemptOutcome`).
- A last match reads No match (the source answered and nothing fits), Several matches or No answer. No match is never worded Not found, which is a media file a scan could not find.
- In Change match, the Title's own entry reads matched now. A film entry listed more than a tenth off the held file's running time reads Shorter or Longer (`LENGTH_LABEL`).

## Stages

Rust `Stage`, column `stage`. Search to Place always run in this order.

| Stage | snake_case | Meaning |
|---|---|---|
| Search | `search` | Ask Trackers for Releases. |
| Decide | `decide` | Parse Releases, run the Rule chain, rank and choose. |
| Fetch | `fetch` | Hand the chosen Release to the download client. |
| Process | `process` | Run the Processor, if one applies, over the finished Download. |
| Place | `place` | Match files to Parts, verify them, and put them in the Library. |
| Move | `move` | The Stage of a Move to Job stored by an older build. A move is Tasks now. |

## Engine

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Engine | `Engine`, `EngineSettings`, `ScheduleSettings` | `engine` | Walks Jobs through the Stages. Its worker runs inside `serve`. Crate `bowerbird-engine`. |
| Worker round | `Engine::round_at`, `Engine::pace`, `pacing` (`Pacer`, `Backoff`) | `bowerbird_worker_rounds_total` | One pass of the worker's Jobs loop, every 30 s or when an operation wakes it. Its timing is "pace", never "schedule". |
| File work | `FileWork` | | One Job's Process and Place, run apart from the Worker round, one Job at a time. |
| Plugins | `Plugins` | | The plugins Jobs run over, chosen once in `main.rs`. |
| Mode: Active, Shadow | `bowerbird_core::Mode`, `Mode::is_shadow`, `ServerSettings::mode` | `server.mode`, `active`, `shadow`, `mode` (`system_info`) | The run mode, read once at start. Active downloads what it chooses; Shadow chooses and records, and adds nothing. Not `CollectMode`. |
| Indexers | `Indexers` | | One Indexer per Tracker in Config, asked at every Search. |
| Stuck: not started, stalled | `Stuck`, `StuckKind`, `stall::Limits`, `DownloadClient::why_stuck` | `stuck`, `not_started`, `stalled`, `since`, `reason` | A running Download with no byte yet, or no new one for a while, or too few for `downloads.stuck_after`. Only time the client calls downloading counts. `reason` is the client's own why. |
| Give up a stuck Download | `Engine::give_up_stuck`, `Slow`, `stall::Pace`, `DownloadSettings::stuck_after`, `least_daily_progress` | `stuck_downloads`, `downloads.stuck_after`, `downloads.least_daily_progress`, `slow` | A Download that gained less than the least a day for that long is canceled and its Release Blocked, unless it must finish. `slow` is the day it is measured over and since when it gains too little. |
| Alternatives | `JobRecord::alternatives`, `Alternatives`, `JudgedAlternatives` | `alternatives` | The other fitting Releases a Job knows once it has chosen. They are looked at first when its Profile rules its Download out. |
| Seeding | `job::Seeding` (`job::Hold::Own`) | `job.seeding_since`, `job.placed` | A Download whose files are placed, kept to seed until its Tracker's Seeding rule removes it. |
| Seeding rule | `SeedingRule`, `Tracker::seeding_rule` | `seeding` | Whether a Tracker's Downloads are Unmanaged or Managed, with the conditions. A Tracker that states none is Unmanaged. |
| Unmanaged | `SeedingRule::UNMANAGED` | `enabled: false` | Bowerbird never removes a complete Download of this Tracker. The client's own limits apply. |
| Managed | `SeedingRule::enabled`, `RemoveWhen` (`remove_when`) | `enabled: true`, `ratio`, `seed_time`, `remove_when` (`any`, `all`) | Bowerbird removes a complete Download once its conditions are met: the first of them (`any`) or all (`all`). |
| Seed time | `SeedingRule::seed_time` | `seed_time` | How long a Download seeds before Managed removes it, counted from when it was placed or its Job let go of it. `0s` removes it at once. |
| Put off | `JobRecord::put_off`, `Transition::put_off`, `job::OtherTitleHolds`, `DownloadHolder::placed_as` | `job.put_off` | A Release whose Download another Title's Job already runs. The Job waits at Fetch, across restarts too, until that Job lets go: then it takes the Release, or refuses it if the other Job placed files from it. |
| No room | `JobRecord::no_room`, `Transition::no_room`, `SeedingOut::no_room`, `Processed::NoRoom`, `Claims`, `Engine::room_for`, `Engine::follow_room` | `job.no_room` | A Release whose Media path has too little free space for it. The Job waits at Fetch, across restarts too, until the Media path loop finds the room. On a Download kept in the client: what must be exceeded for its file or archive to be tried again. |
| Profile check | `ProfileCheck`, `job::ask_profile_check`, `job::profile_checked`, `Engine::ruled_out_by_edit`, `SaveNote::ruled_out` | `job.profile_check`, `ruled_out` (`settings_save`'s written Profile) | Whether a running Download is to be judged again under its Title's Profile (`asked`). Older Jobs say `out` for one already ruled out, which reads the same. Only a change that starts its searches asks. |
| Found missing | `PartRecord::found_missing_at`, `want::found_missing` | `part.found_missing_at` | When an Import or a scan found the Part missing. Pacing reads it as searched then. |
| Seeding out | `SeedingOut`, `job::Seeding` (`job::Hold::SeedingOut`) | `job.seeding_out`, `title_list_refusals.seeding` | A complete Download that was refused, canceled or left by a failed Job, with nothing placed from it. It stays in the client as long as its Tracker's Seeding rule says. |
| Cross-seed | `CrossSeed`, `CrossSeedCandidate`, `SeedingOut::cross_seed`, `Plugins::cross_seeding` | `tracker.cross_seeding.enabled`, `job.cross_seeds`, `checking` (`download_list`), step `cross-seed` | A Download added over the files of another, from a second Tracker that has the same Release. Nothing is downloaded. |
| Partial cross-seed | `partial`, `CrossSeedMatch::Partial`, `SeedFolder`, `SeedingOut::to_fetch` | `tracker.cross_seeding.match`, `tracker.cross_seeding.max_download`, `job.seed_folders` | A Cross-seed with the same video and other small files. It has a folder of its own with hard links to the videos, and the client downloads the rest there. |
| Step outcome | `StepOutcome` | `outcome` | `ok`, `accepted`, `rejected` or `failed`. |
| Refusal | `Refusal`, `RefusalId` | `refusal`, `refusal_id`, `title_list_refusals`, `title_clear_refusals`, `title.refusal_cleared`, `keep`, `refusals` (`WantDetail`: one per Release name, of its missing Parts), `forgotten` (`JobRefusal`: no Refusal of its Job names the Release now) | A Release refused for a Part, with the reason. Decide never takes it for that Part again. Not a Rule's reject. |
| Refusal cause | `RefusalCause` | `cause` | Why a Release was refused, in one word: `not_added`, `failed`, `not_started`, `stalled`, `vanished`, `short`, `processor`, `verify`, `sample`, `below_claim`, `no_video`, `wrong_video`, `wrong_language`, `other_length`, `no_audio`, `unchecked`, `wrong_torrent`, `other_title`, `canceled`, `unsure`. Older Refusals say `ruled_out` for one a Profile change replaced, and say `verify` where newer ones say `sample` or `below_claim`. |
| Blocked | `Refusal::blocked_by`, `Refused::blocked`, `pick::blocked` | `blocked_by`, `Blocked` (`title_list_releases`'s `ruled_out`) | A Refusal made because this Release's Download was canceled, by a person or as stuck, or another was picked over it. Decide never takes it again for any Part of the Title, but a pick may. |
| Cancel a download | `JobRecord::cancel`, `job::DownloadCancel` (the stored ask), `TitleCancelDownload`, `job::ask_cancel`, `Engine::cancel_download` | `title_cancel_download`, `cancel` | A person's ask to stop a running Job's Download: the worker removes it with its files, ends the Job and leaves the Release Blocked. Not `title_cancel`; the Want stays open. |
| Best | `RELEASE_CHOICE_LABEL.best`, `want::PickAnswer::BestRelease`, UI `addedWith` | `picked: false` (`title_create`) | The add dialog's first answer to Release: Decide chooses. Also used when nothing listed can be picked. |
| Choose | `pick.rs`, `Engine::pick`, `PartRecord::picked`, `Job::picked` (stored `JobRecord::picked`), `TitleListReleasesOutput` | `title_list_releases`, `release_name` (`title_create`, `title_set_pick`), `picked` (`WantDetail`), `job.picked`, `held` (`ListedRelease`), `reason` (`ListedRelease`) | A person takes one Release from `title_list_releases`, overruling the Profile and the Rules ([which](choosing.md#what-a-pick-overrules)). Its file is not bettered until Search now, another pick or a Profile change. `held` marks the Release a held file came from. |
| Pick lists | Memory cache `pick::PickLists`, `KEPT_FOR`, `pick::Open`, Nudge `ReleaseList` | `title_list_releases`'s `progress` and `asking`; Nudge `release_list` | `title_list_releases`'s answers, kept half an hour so that a pick needs no second search, and the lists whose Trackers are still asked. |
| Tuner search | `TunerSearch`, `TunerSearching`, `SearchFailed`, `Engine::start_tuner_search`, `Engine::tuner_search`, `Engine::tuner_answers`, Nudge `TunerSearch` | `release_rank`'s `search`, `searching` and `search_failed`; Nudge `tuner_search` | A search a Tuner card asks for. It makes no Job and takes nothing; its answers become the Title's Last search. Not a Task, since it keeps nothing across a restart. |
| Last search | `last_search.rs`, `LastSearch`, `FRESH_FOR`; table `last_search_result` | `release_rank`'s `searched_at`; `replacements[].searched_at` | What each Tracker last answered for a film, season or episode. Under 12 hours old it may be acted on; older, its links are dropped and it only gives estimates. |
| Library search | `library_search.rs`, `TitlePreviewTask`, `LibrarySearchLine`, `LibrarySearch` (UI); tables `library_search`, `library_search_title` | `library_search`, `library_search_get`, Task kind `title.preview`, `/settings/tuner/search` | The search of every Title a tuning save judges anew, one Task per Title, started by a person. It downloads nothing until Apply. Not Preview, the dialog before the save. |

## Placement

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Placement | `Placement` | `placement` | One file put at a destination in one step, by the first Placement method that works. Not a Placement rule. |
| Placement method | `PlacementMethod` | `method` | What the placer calls to put a file there: `block_share`, `reflink`, `hardlink`, `copy`, or `move` (only from an Unpack folder). |
| Placed as | `PlacedAs` | `placed_as` | What a placed file is on disk, in the same words everywhere: hard link, shared, copy, or move. |
| Probe | `StorageProbe`, `Placer::probe`, `MediaPathProbe` | `media_path_storage`, `read_only` | Placing a small file once by each method in a Media path, to learn whether it can be written, and whether Move to can put a file there (`cannot_move`). What works there is only listed: a Placement tries again for each file. Never run in Shadow. |
| Copy check | `Placer::check_copy`, `Engine::check_copies`, `CopyChecks`, `Nudge::CopyCheck`, `WarningKind::FilesCopied` | `copies`, `files_copied` | Placing a 1 MiB file from a Media path's download folder into it, to learn whether files there are hard links, share blocks or are copies. Kept in memory only. Runs in Shadow too. |
| Folder check | `Engine::check_folder`, `FolderCheck`; UI `folderAsked`, `downloadsAsked`, `FOLDER_REASON` | `media_path_check`, `folder`, `overlaps` | A Probe of a typed folder before it is a Media path, recorded nowhere. In Shadow it does not probe. It runs the copy check in either mode. With `downloads`, the folder is a Download folder, and it says only whether it is found and what it overlaps. |
| Folder list | `FolderList`, `FolderListOutput`; UI `BrowseFolder` | `folder_list` | The names of the folders in one folder on the server, to pick a Media path's folder with Browse. |
| Guard | `bowerbird_library::guard`, `Guard`, `Clearance`, `Overwrite` | `guard` | The one way a file under a Media path is deleted or placed. [file-safety.md](file-safety.md). |
| Own folders, overlap | `OwnFolders`, `Overlap` | `overlap` | Bowerbird's own folders, which no Media path may hold or lie in. |
| Save path overlap | `save_path_overlaps`, `WarningKind::SavePathOverlap` | `save_path_overlap` | A Media path that holds a Download folder, or lies inside it. `settings_save` refuses to make one, and one already there raises a Warning. |
| Placing file | `DestinationPath::placing_path`, `is_placing_name`, `bowerbird_engine` module `placing` | `placing` | The hidden `.<name>.bowerbird-<job id>` a Placement writes before the file gets its final name. |
| In flight | table `in_flight`, `in_flight::record`, `in_flight::forget` | | The destinations a Job or move Task is placing at, recorded before anything is written there. A scan leaves them alone, after a restart too. |
| Fallback | `Fallback` | `fell_back` | A Placement method skipped because the filesystem could not do it. |
| Placed | `Placed` | | What a Placement reports: its method, what it was placed as, its bytes and Fallbacks. |
| Source path, destination path | `SourcePath`, `DestinationPath` | `source`, `destination` | A Placement's two files. Not the video Source. |

## Library

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Naming | `naming::placed_path`, `NamingSettings` | `naming` | Where a placed file goes under its Media path, by the formats a person sets. As shipped: `Title (Year)/Title (Year) [Quality][HDR]`, or for an episode `Title (Year)/Season 01/Title - S01E05 [Quality][HDR]`. A file with no HDR has no HDR bracket. |
| Name format | `NameKind`, `NameValue`, `NameFault`, `name_format::written` | `film_folder`, `film_file`, `show_folder`, `season_folder`, `specials_folder`, `episode_file` | A folder's or file's name as text with values in braces: `{title} ({year})`. |
| Name rule | `NameRule`, `NamingSettings::file_format` | `naming.rules` | The Name format for the files of the films or shows whose Tags match. The first that matches counts. |
| Library path | `LibraryPath` | `path` | A path in the Library, relative to its Media path. |
| Live, replaced (retire) | `media_file::live`, `media_file::retiring`, `media_file::replace`, `media_file::replace_in_place`, `ReplacedFile` | `replaced_by`, `replaced`, `replaced_files` | A media file is live until an upgrade replaces it or a scan marks it gone. A replaced file's row stays until a new file of the same Part is recorded at its path. |
| Gone | `media_file::mark_gone` | `gone`, `gone_at`, `confirm_gone`, `refused` | A media file a scan found missing and could not find anywhere else. When every one is missing, the scan asks (`confirm_gone`). |
| Not found (media file) | `MediaFile::not_found`, `media_file::set_not_found` | `not_found` | A media file a refused scan did not find at its path, until a scan finds it or marks it gone. Not the metadata source's `not_found`, which reads No match, nor the page an unknown id gives. |
| Moved (media file) | `media_file::follow` | `moved` | A media file a scan found at another path, by its size and Header. Its record moves with it. |
| Adopt | `Adopted`, `media_file::adopt_kept`, `want::AdoptKeptOf` | `adopted`, `library_adopt`, `title.file_matched` | Recording a file already in a Media path as a media file. |
| Adopted by hand | `MediaFile::by_hand`, `media_file::record_by_hand` | `by_hand` | A media file a person matched to its film or episode with `library_adopt`. An Import does not move it. |
| Ignored | `Ignored` | `library_ignore`, `library.ignored`, `library.unignored`, `undo`, `ignored` | A path a person said is not media. Dismiss on the Import tab sets it. No scan lists it again until an agent takes it back. |
| Library scan | `LibraryScan`, `MediaPathScan`, `LibraryScanStarted`, `Scanning`, `ScanProgress`, `Nudge::Scan`, `Nudge::ScanProgress` | `library_scan`, `media_path.scanned`, `moved`, `scanning` (`media_path_list`), `progress` (`media_path_list`), `scan` and `scan_progress` (Nudges) | Walking the Media paths: follow what moved, adopt what is new, mark what is gone. Each Media path's scan is a `media_path.scan` Task. |
| Clues | `Clues`, `recognize` | | What a film's file says about itself beyond its name: container tags or an `.nfo`. |
| Season folder | | `season_folder` | A show folder's subfolder holding one season. |
| Files' name | `FilesName`, `files_name`, `find_adopted` | | The name and year a Title's video files give. It is tried when the Title's own name finds nothing, or only a Near match. |
| File numbering | `FileNumbering` | | Which Part of a show a file names: a Part number, an Air date or an Absolute number. |
| Scan refusal | `ScanRefusal`, `ScanRefusalCause` | `refused`, `scan_refused`, `none_found`, `missing`, `unreadable`, `overlap`, `failed` | Why a scan changed nothing in a Media path beyond marking files not found. `none_found` carries how many files are recorded. Not a Refusal. |
| Unmatchable | `Unmatchable`, `Unmatched`, `MediaPathUnmatched` | `unmatched`, `reason`, `library_unmatched`, `under`, `waiting` | Why a scan left a file alone. |
| Unscanned | `Unmatchable::Unscanned` | `unscanned` | A film or episode the last scan passed because it was Ignored. The next scan takes it in or lists it. Not Not scanned, a Media path no scan has walked. |
| Import tab | `ImportScreen`, `useUnmatched` | `/?unmatched` | The Library's last tab: one list of what is on disk with no Title, then the Titles that need a match. Shown only when it has something. Not an Import from Radarr or Sonarr. |
| Not imported | `Unmatchable::NotImported`, `FoundOnDisk`, `StoredFound`, `SeasonOnDisk` | `not_imported`, `found` | A film's file or a show's folder a scan recognized that no Title has. A person imports or dismisses it. |
| Fit | `Fit`, `Sure`, `pick::fit` | `fit`, `sure`, `yes`, `no`, `several`, `none` | Whether a search's results name the one Title asked for: only a single result with that name and year is sure. |
| Complete, Incomplete (Title) | `PartCounts::complete`, `TitleFilter::complete` | `complete` | A Title holding every Part its card's bar shows, or fewer. A Library filter, never stored. Not Incomplete, a file that is not whole. |

## Plugin points

| Term | Rust trait | snake_case | Meaning |
|---|---|---|---|
| Metadata source | `MetadataSource`, `MetadataSourceName`, `Sources`, `Routing`, `Watched`, `FilmSource`, `ShowSource`, `MetadataSettings`, `MetadataClient`, `SourceKey`, `METADATA_SOURCE_LABEL`, `sourceWords` | `metadata_source`, `metadata.films`, `metadata.shows`, `films_source`, `shows_source` (`system_info`) | Where a Title's Parts and dates come from: films from `metadata.films`, shows from `metadata.shows`, each `relay` unless set. [metadata.md](metadata.md). |
| TMDB | `Tmdb`, `TmdbSettings` | `tmdb` | The Movie Database, for films and shows. Asked directly it needs `tmdb.api_key`. Crate `bowerbird_metadata::tmdb`. |
| TheTVDB | `Tvdb`, `TvdbSettings` | `tvdb`, `tvdb.api_key`, `tvdb.pin` | TheTVDB's own API, for shows, read with your key, and a PIN if the key is a subscriber's. Crate `bowerbird_metadata::tvdb`. |
| Episode order | `EpisodeOrder`, `EpisodeOrderName`, `OrderedEpisode` | `orders`, `dvd`, `absolute`, `alternate`, `regional`, `alternate_dvd`, `alternate_two` | Another way TheTVDB numbers a show's episodes besides the aired one, which numbers its Parts. `title_read` serves them. |
| Episode id | `Part::tvdb_id`, `PartMetadata::tvdb_id` | `tvdb_id` (on a Part) | TheTVDB's id of one episode. It joins a Part to its place in each Episode order. |
| Reading | `reading::Reading`, `reading::Orders`, `reading::Read`, `reading::Named`, `reading::Evidence`, `reading::PackReading`, `reading::PackRead` | | What one Episode order makes of a Release name's season and number: a Part, or an episode no Part is. The aired reading stands unless evidence rules it out. [choosing.md](choosing.md). |
| File list | `torrent_files`, `Engine::file_list`, `file_numbers`, `JobRecord::listed` | `file list` (a step) | The files in a Download, from its torrent file at Fetch, or from the client once a magnet completes. A season pack's file list decides its Reading. [choosing.md](choosing.md). |
| Unsure | `RuledOut::Unsure`, `Read::Unsure`, `PackRead::Unsure`, `RefusalCause::Unsure`, `Refusal::unsure`, `Missed::unsure`, `want::unsure` | `unsure` | A Release whose Readings differ, with nothing to settle them. It is not taken, but a person may pick it. Not a Warning. |
| Relay | `Relay`, `bowerbird_relay::Handler` (the server), `MetadataSettings`, `PROJECT_RELAY`, `Through`, `RelayAbout`, `RateLimitKey::Relay`, `RelayRefusal` | `relay`, `metadata.relay_url`, `relay_about` | A server run by the project that caches TMDB's and TheTVDB's answers, so an install needs no keys. `metadata.relay_url` may name another. A relay refusal, the relay turning a call down itself, is not a Refusal. [relay.md](relay.md). |
| Relay format | `relay::encode`, `relay::decode`, `relay::encode_search`, `relay::decode_search`, `relay::FILM_PATHS`, `relay::SHOW_PATHS`, `relay::TMDB_SHOW_PATHS`, `relay::spelled`, `RelayFormat`, `Through::format` | `/search/film`, `/film/tmdb/`, `/show/tvdb/`, `/tmdb-show/tmdb/` | The relay's own answer: one gzip JSON per search, film or show, whichever source it came from. A relay answers in no other. |
| Relay config | `RelayConfig`, `bowerbird_relay::config::Startup`, `StartupError`, `RelayAddress`, `ServedUpstream`, `PathRule`, `Pace`, `RELAY_RATE_LIMIT` | `/about`, `pace`, `paths`, `min_version`, `keep_secs` | What a relay serves at `/about`: its sources and credits, its paths, the pace to keep, and the lowest Bowerbird version it serves. Not a Config. `Startup` is the relay's own TOML file. |
| Too old | `WarningKind::RelayTooOld`, `RelayAddress::too_old` | `relay_too_old`, `client_too_old` | A relay refusing this Bowerbird's version, by a 426 `client_too_old` or its `min_version`. The relay is not asked until that changes or the daily check, and one Warning says to update or set your own keys. |
| Relay store | `bowerbird_relay::store::Store`, `FileStore`, `ObjectStore`, `Answers` (`deploy/relay/worker/answers.ts`) | `store_url`, `cache_dir` | Where a relay keeps its answers until they end: the Durable Object's SQLite for the hosted relay, files for any other. [relay.md](relay.md#what-it-keeps). |
| Feed run | `bowerbird_relay::Handler::run`, `round` (`deploy/relay/worker/rounds.ts`) | `feeds` (in `/about`), `/run` | A relay's hourly reading of what changed at TMDB and TheTVDB, which deletes the stored answers of those Titles. |
| Edge copy | | `cache.enabled` (`deploy/relay/wrangler.jsonc`) | A relay answer kept by Cloudflare's cache in front of the hosted relay, for as long as `Cache-Control` says. A repeat is answered from it before the Worker runs. |
| Held back | `OperationError::held_back` | | A call to a Metadata source that says nothing of the Title: not sent, answered with a wait, or answered by an edge page. It is no failed lookup. |
| Edge page | `RelayAddress::behind_an_edge`, `RelayAddress::answered_as_an_edge` | | A 403 or 5xx from something in front of the relay, told by a body that is not the relay's JSON. The address is not asked for 5 minutes, and 5 more for each further one in a row, up to 60. |
| Relay call | `RelayCall`, `RelayAddress::busy` | `search_budget` | A search or a lookup, which a relay budgets apart. A 503 with Retry-After pauses only that sort of call, 5 minutes at most. |
| Relay build | `about::BUILD` | `build` (`/about`), `BOWERBIRD_RELAY_BUILD`, `release.sh id` | A hash of everything the relay and its Worker are made of. A new one is built and deployed. Not the Build, which is a version and a commit. [relay.md](relay.md). |
| Install id | `InstallId`, `VERSION_HEADER`, `INSTALL_HEADER` | `install_id`, `install_rotate`, `bowerbird-install`, `bowerbird-version` | An install's random id, made at its first start and sent only to a relay, which counts active installs by it and stores it only with Feedback. `install_rotate` makes a new one. |
| Feedback | `Feedback`, `FeedbackSettings`, `FeedbackId`, `SentFeedback`, `Nudge::Feedback`, `feedback` (`deploy/relay/worker/feedback.ts`) | `feedback_add`, `feedback_list`, `feedback.enabled`, `/feedback` | A report about Bowerbird that an agent sends to the project's relay after its user agrees. A table here lists those that went out; one with no answer is `unconfirmed`. [relay.md](relay.md#feedback). |
| Tracker state | `TrackerState`, `trackerState` (ui) | `unset`, `ignored`, `off`, `sign_in_held`, `refused`, `paused`, `failing`, `down`, `working`, `not_read` | One word for a Tracker on Settings > Trackers, the first that holds. `off`: switched off. `unset` and `ignored`: not in `tracker_list`, the second because its Config item does not load. `not_read`: nothing yet shows that it works. |
| Standing | `Standing`, `StandingDetail` | `standing`: `none`, `signed_in`, `working`, `refused`, `sign_in_held` | What Bowerbird holds of a Tracker's sign-in now: a Site session, a Sign-in hold, or the site's last answer to its key. `none` when it holds nothing. |
| Indexer protocol | `IndexerProtocol` | | What the engine asks of an Indexer: Releases for a query, a Feed page, a Release's link, a search's terms. |
| Adapter | `Adapter`, `AdapterId`, `Adapters`, `AdapterIndexer` | `adapter`, `adapter_list`, `adapter_contract` | A header and a Script that turn a site's pages into Listings. A Config item, shipped or added, that serves any number of Trackers. Bowerbird sends every request. [adapters.md](../adapters.md). |
| Indexer test | `IndexerTest`, `IndexerTestInput` | `indexer_test` | One live call to a Tracker's site without saving: a search page, a Feed page with `feed`, or a Look. `secrets` are values for that call alone. |
| Look | `AdapterIndexer::look`, `Adapter::for_a_look` | `look` | An Indexer test that only gets one page of the site, for `indexer_response` to show. It needs no Adapter. |
| Shipped Adapter | `SHIPPED`, `ShippedAdapter`, `place_once` | `shipped`, `shipped_item`, `not_in_config`, `differs_from_shipped` | An Adapter in the binary. A start places each in Config once; after that it is an ordinary item. |
| Adapter check | `AdapterCheck`, `AdapterProblem`, `AdapterProblemKind`, `Indexers::check_save`, `Indexers::check_saved`, `ListedCheck`, `RequestAsked` | `adapter_check`, `requests`, `fixtures_run`, `problems`, `passes`, `hosts_added`, `check` | What is wrong with an Adapter, found with no network: its header, its source, what it yields on each fixture, and each Site request asked for. Every save of one runs it. Reads Passes, or Fails with a count. |
| Adapter contract | `AdapterContract`, `AdapterContractFunction`, `AdapterContractHostFunction`, `AdapterContractFailure`, `AdapterContractLimits`, `AdapterContractParts`, `AdapterContractBody`, `AdapterContractAdapter` | `adapter_contract`, `guide`, `text` | What an Adapter is written against, served from the tables the host enforces. Not the Contract check. |
| Used by | `ListedAdapter::used_by`, `AdapterContractAdapter::used_by`, `Indexers::used_by`, `SecretEntry::used_by`, `SecretUse` | `used_by` | What names a thing: the Trackers that name an Adapter, or the Config items that name a Secret. |
| Last use | `LastUse`, `Secrets::last_use`, `Secrets::get` (`peek` reads without one) | `last_use`, `at`, `by`; Last used, By | When a Secret's value was last read to be used, and by what. Kept in memory since the start. |
| Sign-in | `SignIn` | `sign_in`, `form` | How an Adapter's site knows who is asking: the form `login` posts. Not a Sign-in method, which is for people. |
| Site session | `SiteSessions`, `SiteSession`, `DaysSignIns`, `SignIns`, `SignInKind`, `SIGN_INS_PER_DAY` | `⟦access:session.<cookie>⟧`, `session_cookie`, `indexer_site_session`, `sign_ins` | The cookies a form Sign-in got, kept per Tracker in memory alone. The day's count of sign-ins is stored, so a restart does not reset the limit. Not a Session. |
| Sign-in hold | `SignInHold`, `HoldWhy`, `SignInHoldRecord` | `sign_in_hold`, `sign_in_hold_clear`, `tracker.auth_hold_cleared`, `since`, `why` | No form Sign-in is tried for a Tracker until a person clears it. `why` is `refused` or `unexpected`; a sign-in with no answer holds nothing. |
| HTML node | `HtmlNode` | `html()` | One node of a parsed HTML page in an Adapter, read with a small set of selectors. |
| Hosts | `Hosts` | `hosts` | The only hosts an Adapter's requests and links may reach. |
| Site request, Site response | `SiteRequest`, `SiteResponse` | `request`, `response` | What an Adapter asks Bowerbird to send, and what came back. Secrets stand as markers in both; the user name does not in the one a Script reads. |
| Search failure | `SearchFailure`, `engine::search_failure`, `SEARCH_FAILURE_WORDS` (ui) | `failed`, `refused`, `unanswered`, `rate_limited`, `quota_spent`, `unreadable` | Why one search of a Tracker failed. Pages show it by `TrackerAnswers`: Unauthorized, Not answering, Paused, Quota spent, Answer not understood, Failed. |
| Search terms | `SearchTerms`, `IndexerProtocol::search_terms`, `SiteRequest::terms`, `engine::asked_terms`, `release_spelling` | `terms` | The words or filter a search sends a Tracker, served with the Releases it brought or its Search failure. |
| Page token | `PageToken`, `FeedPage` | `next` | Where the next Feed page starts, as the site said. |
| Typed failure | `FAILURES`, `Failure` | `signed_out`, `site_said`, `changed`, `challenge` | What an Adapter throws to say why a page or sign-in failed. |
| Challenge | `bowerbird_http::is_challenge`, `HttpError::Challenge` | `challenge` | A second factor, CAPTCHA or browser check a site puts in front. Bowerbird never answers one. |
| Parser | `Parser` | `parser` | Reads a Release name into fields: `FilmParser`, `ShowParser`. [parser.md](parser.md). |
| Rule | `RULE_CHAIN` entries | `rule` | Accepts or rejects a Release, whatever its Profile. |
| Download client | `DownloadClient`, `DownloadClientKind`, `DownloadClientNow`, `ClientDownload`, `DownloadSummary` | `download_client`, `downloads.client`, `download_list`, `client`, `seeding_since` | Adds, reads and removes Downloads in its category. |
| Client test | `ClientTest`, `client_test::joint_check` | `test_client`, `client` | One call to the download client with the values of a `settings_save` that saves nothing. |
| Client state | `ClientState`, `OperationError.client_state` | `off`, `down`, `refused`, `error`, `ready` | Where the download client stands. `error`: it answers, but would not add a Download or stopped one on its own error. |
| Processor | `Processor` | `processor` | Makes new files from a Download's into the Unpack folder, never changing the Download. Unpack is the only one. |
| Container reader | `ContainerReader`, `HeaderReader`, `Container`, `Picture`, `Color` | `container_reader` | Reads a video's container headers without decoding: Matroska, MP4, AVI and MPEG-TS. `Tracks` is every video, audio and subtitle track they state, `Color` what they say of HDR. A fact not stated is not known; `Color::silent` means headers read through the first frame that state no color, so not HDR. |
| Matcher | `bowerbird_library::match_files` | `matcher` | Files to Parts. |
| File match | `bowerbird_library::FileMatch` | | A file the Matcher assigned to a Part. |
| Placer | `Placer` | `placer` | Puts files in the Library. |
| Sink | | `sink` | Sends Events out from the event log, by its own cursor. The Jellyfin sink and the Plex server are the two. |
| Unpack folder | `Engine::remove_unpack_folders` | | The hidden `.bowerbird-unpack-<job id>` at the root of a Job's Media path, where its Processor writes. |
| Move folder | `moving::move_folder_name` | | The hidden `.bowerbird-move-<task id>` at the root of the destination Media path, where a move Task writes its copy before the rename. |
| Unpack | `Unpack` | `unpack` | The Processor that extracts videos from RAR and zip archives. |
| Unread archive | `Unread`, `Processed::Done::unread` | | An archive the Processor could not read: damaged, encrypted, or of a kind it does not know. It refuses the Release only when it may hold a wanted video. [process.md](process.md). |
| Verify | `verify` | `verify` | Checking each matched video's headers before Place: readable, long enough, meeting a Level at its real resolution, and with audio in a taken language. [process.md](process.md). |
| Unchecked | `Unchecked`, `plugin::unchecked`, `ReadFailure` | `unchecked`, `storage.allow_unchecked_files`, `cannot_open`, `empty`, `cut_short`, `unreadable`, `declared_bytes` | A video whose container Bowerbird did not read. `empty`: 0 bytes. `cut_short`: smaller than its container says (`declared_bytes`). `unreadable`: will not parse. `cannot_open`: will not open; a held one still holds its Part. |
| Incomplete | `Incomplete`, `Incomplete::of_held`, `media_file::incomplete` | `file_incomplete` | A video that is not whole, with no doubt: its container says more bytes should be there or will not parse, or a film runs under half its listed time. Not the Library's Incomplete filter. [process.md](process.md). |
| Longer | `Longer`, `media_file::longer`, `file_warnings::warn_longer`, `file_warnings::warn_placed`; `LENGTH_LABEL.longer` | `file_longer` | A held film that runs half again its listed time or more, most likely another film under its name. It only warns. [process.md](process.md). |
| Refuse | `Processed::Refused` | `rejected` | Giving up on a Release whose bytes are wrong, or that cannot give its Parts what it claimed. It becomes a Refusal. |
| Blame | `Blame`, `cannot_read` | | Who acts when a finished Download's file cannot be read. `Release`: the bytes are wrong, and the Release is refused. `Person`: Bowerbird cannot reach the file, and nothing is refused. |
| Fake | `Fake<Trait>`, e.g. `FakePlacer`; `FakeFeed` | | An in-memory plugin for tests, in `bowerbird_core::fake` behind the `fake` feature. |
| Wait | |  | How a test waits: for a condition, up to a deadline. Never for a length of time. |
| Local run | | `local/` | Bowerbird built from this checkout beside a real qBittorrent, to check what CI does not ([#14](https://github.com/delicatematter/bowerbird/issues/14)). |

## Crossing the plugin points

The data the plugin-point traits take and return. `Release`, `ParsedRelease`, `Profile` and `ExternalIds` are at the `bowerbird_core` root; the rest sit beside their trait in `bowerbird_core::plugin`.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| External ids | `ExternalIds` | `ids` | A Title's or Release's ids in outside databases: `tmdb_id`, `imdb_id`, `tvdb_id`. |
| Title query | `TitleQuery` | | What a Metadata source is asked: Kind, name, year. |
| Title metadata | `TitleMetadata`, `PartMetadata` | | What a Metadata source knows about a Title and each of its Parts. |
| Show status | `ShowStatus`, `Title::status` | `status` | Whether a show is `continuing` or `ended`. |
| Show type | `ShowType`, `TitleFacts::show_type`, `Title::show_type` | `show_type` | What sort of show the source says it is (`scripted`, `talk_show`, …). The shipped Automations read it; it does nothing else. |
| Release dates | `ReleaseDates` | `release_dates` | When a Part comes out: `cinema`, `digital`, `physical`, or `air`. Not a Release. |
| Search query | `SearchQuery` | | What the Search stage asks every Tracker: `film` or `show`, a show's Numbering Tag as `air_date` or `absolute`. |
| Download link | `DownloadLink` | `link` | Where a Release is fetched from, secrets as markers. Its Indexer fetches it. |
| Variable | `Variable` | `variables` | A value an Adapter asks of each Tracker that uses it: text, a choice, or a Secret. |
| Access | `Access` | `access` | A Tracker's named secret values, resolved from its Config. |
| Link Access | `LinkAccess` | `link_access` | Secret values a site puts in its own links, taken from its answers and kept in memory. |
| Plain parameter | `Adapter::plain_params`, `Contract::plain_params` | `plain_params` | A query parameter an Adapter names as no secret (`id`). Every other query value in a link must be a Secret marker. |
| Listing, Listing page | `Listing`, `ListingPage` | `listings`, `next` | One release as a site reports it, and what one Site response yields. |
| Recent Site responses | `RecentResponses`, `RecentResponse` | `indexer_response`, `responses` | An Adapter's last 4 Site requests and responses, in memory, for repair. The Adapter page calls them Recent answers. |
| Recorded response | `RecordedResponse`, `RequestFunction`, `TestedResponse`, `Yield`, `run_recorded` | `responses`, `yields` | A Site response, real or hand-written, with the function it answered. The Adapter is run on it with no network. |
| Adapter fixture | `AdapterFixture`, `FixtureExpect`, `FixtureName`, `FixtureSource` | `adapter_fixture`, `adapter_fixture_keep`, `expect`, `at_least` | A Recorded response kept with an Adapter under a name, and what it should yield. A shipped Adapter comes with some. |
| Listing report | `ListingReport`, `ListingDrop` | `listings`, `read`, `dropped` | What the Contract check made of one Listing in `indexer_test`. |
| Site id | `Listing::site_id` | `site_id` | The site's own torrent id. |
| Contract check | `Contract`, `Checked`, `DropReason`, `Dropped` | `dropped`, `bowerbird_indexer_listings_dropped_total` | Turns Listings into Releases, dropping and counting those that break the contract. |
| Secret marker | `SecretMarker` | | What stands for a Tracker's secret value at rest and in logs (`⟦access:api_key⟧`), or for a value a link may not carry, named by where it was (`⟦access:query⟧`). |
| Filled link | `FilledLink` | | A Download link with its markers filled. It goes in a request and nowhere else. |
| Fetched link | `FetchedLink`, `TorrentFile` | | What the Indexer gives the download client: a torrent file or a magnet. |
| Candidate | `Candidate` | | What a Rule reads: the Release, its Parsed release and the Title. |
| Decision | `Decision` | `decision` | One Rule's Verdict and reason for one Release. |
| Verdict | `Verdict` | `verdict` | `accept` or `reject`. |
| Rule chain | `RULE_CHAIN` | | The fixed Rules every Release passes. Crate `bowerbird-profiles`. |
| Chain decision | `ChainDecision`, `RuleDecision` | `rules[]` | What the whole Rule chain says about one Release. |
| Chain settings | `ChainSettings`, `ChainSettingsOf` | `engine.languages`, `storage.allow_unchecked_files`, `matching.refuse_names_in_other_languages`, `matching.refuse_unrelated_name` | The settings the Rule chain reads, all taken at one moment. |
| Name checks | `NameChecks`, `MatchingSettings::names`, `NAME_NOT_THE_TITLES`, `ALIAS_WITHOUT_YEAR` | `matching.refuse_names_in_other_languages`, `matching.refuse_unrelated_name` | The `matching` switches a Release's name is judged by, all on unless set: which names count by language, and refusing a Release whose name is none of the Title's though its id agrees. |
| Shipped Profile | `shipped_profiles`, `setup_profiles` | | `2160p-lossless`, `2160p-compressed`, `1080p-lossless`, `1080p-compressed`, `any`: what setup saves once. After that, a Profile like any other. |
| Retired Profile | `RETIRED`, `Retired` | | One an older build shipped and setup no longer saves: `1080p`, now `1080p-web`, and `4k`. |
| Profiles | `Profiles`, `CompiledProfile`, `ProfileSummary` | `profile_list` | Every Profile by id, compiled. |
| Profile check | `ProfileCheck`, `LevelCheck` | `profile_check`, `release_name`, `part_count`, `lacked`, `why`, `rule_reason`, `language_judged` | Judging a release name or a Quality against a Profile, Level by Level, and a name by the Rules that need nothing else. |
| Upgrade | `CompiledProfile::upgrade`, `Upgrade`, `WantFacts::upgrades`, `WantState::done`, `Looking` | `upgrade`, `upgrading`, `wants_better`, `looks_for_better`, `unmet` | A Release that replaces a media file of a Want: from a higher Level, or with a Score higher by the Upgrade threshold. A Title with no Want, or a canceled one, is never upgraded. |
| Client download id | `ClientDownloadId` | `client_download_id` | A download client's own id for a Download. |
| Info hash | `InfoHash`, `Release::info_hash`, `TorrentHashes` | `info_hash`, `info_hashes` | A torrent's v1 id, lowercase hex. For v2 or hybrid, the SHA-256 one cut to 20 bytes; a hybrid has both. |
| Download figures | `DownloadFigures`, `downloadFigures` | `reported_state`, `bytes`, `bytes_done`, `bytes_per_second`, `upload_bytes_per_second`, `seconds_left`, `seeders`, `leechers`, `bytes_downloaded`, `bytes_uploaded`, `ratio` | What a client reports of a Download beyond state and progress. `downloadFigures` picks the ones every page shows. |
| Download state | `DownloadState` | `state` | `queued`, `downloading`, `paused`, `completed`, or `error`: the client stopped it on its own fault, and it waits. |
| Download progress | `DownloadProgress` | `Job::download`, `downloads`, `reported_at` | A running Download as its client last reported it, with its Parts. |
| Stopping | `DownloadProgress::stopping`, `DownloadSummary::stopping` | `stopping` | A running Download none of whose Jobs still want a Part of it. They let go of it at the worker's next round. |
| Live read | `Engine::read_live_progress`, `Engine::keep_states` | | Every running Download, read every 2 s while a Live stream is open. Only a new state is stored. [downloads.md](downloads.md). |
| Download file | `DownloadFile` | `files[]` | One file of a Download, or one a Processor made: path and bytes. |

## Indexers

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Feed | `Feed`, `IndexerProtocol::feed_page` | `feed`, `feed_list`, `new_releases` | An Indexer's list of its newest Releases, polled by the `new_releases` Schedule. |
| Cursor | `Cursor` | `cursor` | The newest Release a Feed's last complete poll processed, passing over those dated ahead of now. |
| Gap | `FeedRow::gap_opened_at`, `FEED_GAP_LABEL` | `gap_open` | A poll that did not reach its Cursor within 20 pages, so Releases may have been missed. One that missed 2 hours or more queues a staggered search, at most once a day per Tracker. |
| Staggered search | `Engine::missing_searches`, `queue_missing`, `missing_starts`, `OwedSearch::missing_only`, `FeedRow::missing_searched_at` | Task kind `title.search_missing` | One search of everything missing on one Tracker, a minute apart, after it is added or has a Gap of 2 hours or more. |
| Seen | `feed::SEEN_FOR` | `release_seen` | A Release id a Feed showed: not judged again for 14 days. `feed_release` keeps the whole Release as long, for a Tracker that is cross-seeded to. |
| Feed reject | `FeedReject`, `feed_reject::for_title` | `feed_reject` | A Feed's Release turned down for a Title with an open Want, Passed over, or naming an episode its show does not list. Kept 14 days for Compare, at most 200 per Title. Not a Refusal. |
| Daily quota | `RateLimit::daily`, `Quota`, `QuotaToday` | `daily`, `quota`, `used`, `reserved`, `left`, `kept_for_feed`, `resets_at`, `quota_resets_at` | Calls a Tracker may take from 00:00 UTC to the next, searches and Feed polls together. `reserved` was charged before a crash and may not have been called. `kept_for_feed` is what searches leave to the day's polls. |
| Waiting | `SearchWait`, `NotSearched::waits`, `TaskWait`, `OwedSearch` | `waits`, `rate_limited`, `quota_spent` | A queued search that every one of its Trackers refuses for now: a pause the site asked for, no free turn soon, or a spent quota. It goes on by itself. |
| Category | `Release::category`, `Listing::category` | `categories`, `site_categories`, `every_category`, `category` | A site's own word in an Adapter's header, mapped to a Kind and sometimes to an audio language. A Release keeps the one it was listed under. |

## Parsing

What the Parser reads from a Release name.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Parsed release | `ParsedRelease` | `parsed_release` | Everything one Release name says. Its titles are names as written, not Titles. |
| Absolute number | `AbsoluteNumbers` | `absolute_numbers`, `absolute` | A Part's place counted across all seasons, as anime names it: the source's own number, else counted. |
| Air date | | `air_date` | The day a daily show's Part aired, `YYYY-MM-DD`. |
| Season pack | |  | A Release of whole seasons (`ParsedRelease::is_season_pack()`). Not chosen for one missing episode unless a person picks it. |
| Extras | `ParsedRelease::extras`, the Rule `reject_extras` | `extras` | A show Release of bonus material: a season then `EXTRAS`, `Bonus`, `Featurettes` or the like, and no episode number. It holds no Part and is no Season pack. |
| Batch | | | An anime Release of a range of Absolute numbers, `(01-12)`; not a Season pack. |
| Season part | | `season_part` | The `2` of `S03 Part 2`: some of a season's Parts, not saying which. |
| Quality | `Quality` | `quality` | What a Release or media file is: source, resolution, modifier, codec, HDR, audio, 3D, interlaced, and size per Part. It ranks nothing. |
| 3D | `Quality::three_d` | `three_d` | A stereoscopic picture: full 3D, side by side or over-under. No Profile takes it. |
| Interlaced | `Quality::interlaced` | `interlaced` | Named with an `i` height, as `1080i`. No Level reads it. |
| Quality words | `bowerbird_core::words`, `qualityLabel` (UI) | | The one way a Quality is written for people: `Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8GB`. |
| Source | `Source` | `source` | Where the video came from: `cam` … `blu_ray`. A cam, or cinema recording, is any of `cam`, `telesync`, `telecine`, `workprint` (`pre_release`), and no Profile takes one. |
| Resolution | `Resolution` | `resolution` | `480p` (all SD below 576), `576p`, `720p`, `1080p`, `2160p`. |
| Modifier | `Modifier` | `modifier` | What was done to the source: `remux`, `disc`, `raw`, `screener`, `regional`. |
| Revision | `Revision` | `revision` | How often a release was redone (PROPER, REPACK, `v2`). It ranks equals, and is never a reason to upgrade. |
| Codec | `Codec` | `codec` | A video codec, as a Release's name or a file's video track states it: `h265` … `vp9`. |
| HDR | `Hdr`, `Hdr::of`, `Hdr::facts` | `hdr` | Dolby Vision or not, and the HDR base, in one value: `hdr10`, `hdr10_plus`, `hlg`; `dolby_vision` (no base); `dolby_vision_hdr10`, `dolby_vision_hdr10_plus`, `dolby_vision_hlg`. |
| Audio | `Audio` | `audio` | An audio format, from a Release's name or a file's audio track: `aac` … `pcm`. A name reads every DTS-HD as `dts_hd`; only headers tell `dts_hd_ma` from `dts_hd_hra`. |
| Hardcoded subs | `HardcodedSubs` | `hardcoded_subs` | Subtitles burned into the picture. |
| Release group | `group::Group`, `Blanked` | `group` | Who made a Release, usually the `-GROUP` at its end. Every reader of quality, revision, subtitles, 3D or language takes the name with it blanked out. |
| Edition | | `edition` | A cut of a film, as written: `Director's Cut`, `IMAX`. |
| Language | `Language` (`Language::from_code` reads a metadata code), `Spoken` (its points on Languages and whether it is stated alone), `ReleaseLanguage` (a language a Release holds and its `LanguageFrom`), `release_explain`'s `languages` | `language` | An audio language; `original` is the film's own. A Release holds those its name states and its Category's, or `original` when neither says. `LanguageFrom` says where each came from: `name`, `category` or `tracker`. `not_english` is a Category's that says only that it is not English. |
| Languages | `Languages`, `LanguagePoints`, `EngineSettings::languages` | `engine.languages` (`language`, `points`), the Rule `languages` | The Languages taken, each with its points. Their order means nothing. |
| Language standing | `Languages::spoken_of`, `DecidedBy::Language` | `language` (`decided_by`, older rows only), `language_standing` (older Events only) | A file's Language points on Languages, one row of its Score. It never makes a file want better. |

## Import

What Radarr and Sonarr hold, brought over once, or every hour in Shadow. Crate `bowerbird_compare::import`. Not the Library scan.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Import | `Importer`, `import_item`, `ImportCounts`, `ImportState`, `Event::ImportFinished`, `Nudge::Import` | `import_check`, `import_run`, `import_get`, `counts`, `files_moved`, `import.finished` | Reading a Radarr, a Sonarr or both into the Library, never writing to them. Once at setup, or in Shadow every hour. [import.md](import.md). |
| Import source | `ImportSource`, `ApiKey` | `radarr`, `sonarr`, `radarr_url`, `radarr_api_key`, `sonarr_url`, `sonarr_api_key` | Radarr (films) or Sonarr (shows), read over its v3 API. The Import never stores its key; a Compare connection stores its own. |
| Source item | `SourceItem`, `SourceFile`, `ShowMonitoring` | `monitored` | A film or show as its Import source holds it. |
| Skip reason | `SkipReason`, `SkippedItem` | `skipped`, `skipped_by`, `no_ids`, `removed`, `files_elsewhere`, `unmonitored`, `nothing_wanted`, `ended`, `locked` | Why a run left a film or show out, kept per item in `import_get`. Not the Part state `skipped`. |
| Root folder | `SourceItem::root_folder`, `RootFolders`, `RootFolderFound` | `root_folders`, `radarr_root_folders`, `sonarr_root_folders` | The folder an Import source keeps a film or show under, as that source sees it. Not a Media path. |
| Unseen folder | `UnseenFolder`, `unseen::Looked`, `FolderLooked`, `FolderAnswer` | `unseen`, `suggested`, `import_folder_check`, `import_rescan`, `import_unseen_folder`, `import_waiting` | In setup, an Import source's folder none of whose files are found here. The Import waits until a person says where it is here, or leaves it out. The page's Next sends the answers. |
| Import offer | `ImportOffers`, `Offered`, `offerRows` | `offers`, `import_offered` | The download client, Prowlarr or Torznab indexer an Import source uses, offered in setup for a person to save, without its password or key. |
| Source profile | `SourceProfile`, `ProfileMapped`, `SourceItem::quality_profile` | `profiles`, `radarr_profiles`, `sonarr_profiles`, `import_profile` | An Import source's quality profile, and the Profile its items take. |
| Outside every Media path | `MediaPaths::locate` | `outside`, `files_outside` | A file an Import source holds under no Media path. It is counted, never adopted. |

## Compare

In Shadow, Bowerbird's choices set against what Sonarr and Radarr grabbed. "Their" means Sonarr's or Radarr's. Crate `bowerbird-compare`; the engine never calls it. [compare.md](compare.md).

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Compare connection | `CompareSettings`, `Connection` | `compare` (the settings section), `compare.sonarr.url`, `compare.sonarr.api_key`, `compare.radarr.url`, `compare.radarr.api_key` | A stored Sonarr or Radarr: its address in settings, its key a Secret under `compare.`. |
| Compare test | `Arr::reach`, `Reached` | `compare_test`, `ready`, `down`, `refused`, `wrong_app` | One call to a stored connection, answered in the Client state's words. `wrong_app`: something else answered. |
| Compare poller | `Poller`, `POLL_EVERY`, `IMPORT_EVERY`, `Nudge::Compare`, `WarningKind::HistoryUnreadable`, `Importer::run_added` | `compare`, `history_unreadable` | Shadow's own loop: it reads each connection's history every 15 minutes, runs Compare searches, and runs the Import every hour. Not a Schedule. A read that fails raises `history_unreadable`. |
| Compare page | `Compare`, `pairLines`, `comparedLines` | `/compare` | The page over `compare_list`, in Activity's place in the header while in Shadow. A row marks only what differs. |
| Compare record | `CompareRecord`, `RecordKind`, `ComparedPart` | `compare_record`, `grabbed`, `imported`, `failed`, `deleted` | One record of their history, keyed by source and their record id. `deleted`: an upgrade replaced their file. |
| Grabbed from | `GrabbedFrom` | `grabbed_from`, `feed`, `search`, `pick`, `push`, `score` | What found their grab: their RSS sync (`feed`), their search, a person's pick there, or a push from outside. `score` is their custom format score. Not Bowerbird's Feed, Search or Choose. |
| Read point | `compare_record::read_to` | `compare_read`, `read_to` | How far a source's history is read: its newest record, or when reading began. |
| Read back | `READ_BACK` | | The first read of a source, which starts 30 days back. |
| Compared from | `compare_record::compared_from`, `Engine::follows_releases` | `compare_from`, `compared_from` | From when a source's grabs are compared, set once. A grab before it is no row and is not searched for. |
| Compare search | `CompareSearch`, `compare_search::due`, `Engine::list_releases_held_at`, `RuledOutBy::Search` | `compare_search`, `seen`, `search` | Compare's one search for a grab of theirs Bowerbird has no choice for, judged against the file held at their grab. `seen: false`: every Tracker answered and none listed their Release. |
| Last read | `compare_record::last_read`, `CompareRead`, `CompareReads` | `compare_last_read`, `read_at`, `reads`, `late` | When a source's history last answered. `late`: over two polls ago, or never since the first poll began. |
| Compare row | `CompareRow`, `CompareFirst`, `TheirCell`, `BowerbirdCell`, `TheirLine`, `BowerbirdLine` | `compare_list`, `first`, `theirs`, `bowerbird`, `lines`, `nothing` | One film, or a run of episodes, joined by TMDB id, or by TVDB id with season and episode. Each side's cell holds its lines, or `nothing`: why it chose nothing. `first`: who chose first, and by how long. |
| Named (Compare) | `NamedNumbers`, `namedWords` | `named`, `named_differs` | The season and episode their Release's name gives. `named_differs`: they are none of the row's. |
| Compare outcome | `CompareOutcome`, `CompareCounts` | `outcome`, `matched`, `differed` | A Compare row's one word; see the first table below. |
| Differs | `CompareDiff` | `differs`, `release`, `quality`, `hdr`, `tracker`, `size`, `bowerbird_nothing`, `their_nothing` | What differs between the two sides' latest choices on a Differed row, one constant per field the page marks. `bowerbird_nothing`: only they grabbed. `their_nothing`: only Bowerbird chose. |
| Bowerbird's nothing | `BowerbirdNothing`, `SameAsTheirFile` | `nothing`, `not_wanted`, `not_matched`, `not_listed`, `refused`, `ruled_out`, `choosing`, `same_as_their_file`, `not_seen` | Why Bowerbird chose nothing where they grabbed, read at the time of the call; see the second table below. |
| Choice kind | `ChoiceKind` | `kind`, `missing`, `higher_level`, `same_level` | What a Shadow choice does for its Part: fills it, or replaces the held file from a higher Level or the same one. Not a media Kind. |
| Shadow plan | `ShadowPlanOutput`, `UnmetTitle`, `HeldQuality`, `AtTarget`, `LeaveUpgrades` | `shadow_plan`, `shadow_leave`, `unmet`, `missing` | The Titles with files that a Release at their Profile's target would replace, and what leaving Shadow does with them: queue, lock or skip. |
| Their nothing | `TheirNothing`, `FileCutoff`, `their_nothing` | `nothing`, `compare_cutoff`, `compare_cutoff_read`, `met`, `not_met`, `no_file`, `not_read`, `not_connected` | Why Sonarr or Radarr chose nothing where Bowerbird chose, from what the last Import read of their file: its cutoff `met` or `not_met`, `no_file`, `not_read` or `not_connected`. |
| Ruled out by | `RuledOutBy` | `by` | Who judged a Ruled out Release: a Job, a Feed or a Compare search. Not the Rules' `RuledOut`. |
| Compare verdict | `CompareVerdict`, `bowerbird_profiles::judge`, `OnDisk`, `compareVerdictWords` | `verdict`, `takes`, `turned_down` (`by`), `other_title`, `other_part`, `size_unknown` | What Bowerbird makes of a Not seen row's Release, judged now by its name: Takes, Turned down, Other Title, Other episode or Size unknown. Not the Rules' Verdict. |

| Outcome | snake_case | When |
|---|---|---|
| Matched | `matched` | Both chose a Release of the same name, or both kept the same file. Not a Want's Matched. |
| Differed | `differed` | Their latest choices differ, or one side chose nothing. |

| Bowerbird's nothing | snake_case | When |
|---|---|---|
| Not wanted | `not_wanted` | No Title or Want has the id, the Want is canceled or does not cover the Part, or it looked for nothing better than the file held at their grab. |
| Looking up | `not_matched` | Its Want waits for a metadata match. |
| Not listed | `not_listed` | The source lists no such episode yet, or listed it only after their grab. The Want takes it once a refresh lists it. |
| Refused | `refused` | A Refusal names their Release. |
| Ruled out | `ruled_out` | A Job, a Feed or a Compare search judged their Release and turned it down, for a cause other than `not_upgrade`. |
| Choosing | `choosing` | A Job judged their Release and is still choosing. |
| Same file | `same_as_their_file` | A Job judged their Release and found it no better than the held file (`not_upgrade`). Both sides kept one file, so the row reads Matched. |
| Not seen | `not_seen` | Nothing Bowerbird judged or searched for names their Release. It carries a Compare verdict. |

## Operations and surfaces

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Operation | `Operation` | `operation` | One capability, defined once, reachable from every surface. |
| Registry | `Registry`, `Reply` | `registry` | Holds every Operation; the single dispatch path. |
| Tool class | `ToolClass` | | The most an Operation can do: Read, Live read, Settings, Download, Files or Person. Its MCP hints follow from it, and [the guide for agents](../agents.md) lists every tool by it. |
| Operation spec | `OperationSpec` | | A registered Operation with its types erased: name, description, schemas. |
| Surface | | `surface` | A way to reach Operations: REST or MCP. |
| Caller | `Caller` | `caller`, `by`, `callers` | Who is calling: a User by a Session (`OidcUser` when OIDC made it), or a Token. An Event's `by` is its Caller, or none when Bowerbird acted alone. |
| Call context | `CallContext` | | Per-call input besides the arguments: the Caller. |
| Operation error | `OperationError`, `ErrorKind` | `error`, `kind` | The one error shape: kind, message, hint. The hint is for agents. |
| Page | `Page`, `Offset`, `Limit`, `bowerbird_core::page` | `offset`, `limit`, `items`, `total`, `next_offset` | How every list answers: `items`, `total`, `next_offset`. Not a UI page. |
| Load on scroll | `usePagedList`, `MoreOnScroll` (UI) | | How a list read a page at a time grows: the next page is read as its end comes near. |
| Filter chip | `FilterChips`, `chipsOf`, `NoMatches` (UI) | | One active filter shown above a list, which can be removed alone. Clear filters removes them all. |
| Text filter | `TextFilter` (UI) | | A filter typed into a box. It applies after a pause or on Enter, once the text reads as a value. |
| Filter bar | `FilterBar` (UI) | | A list's filters: the name box, the sort, a Filters button for the rest, and the Filter chips. |
| Joined | `Joined`, `SEPARATOR` (UI) | | Figures joined by " · " in one span, so that no line starts with a dot. |
| UI | | `ui` | The web app, served at `/`; a client of REST, not a Surface. |
| Event group | `EventGroup`, `GROUP_LABEL` (UI) | `?event=<group or name>` | Activity's Event filter groups: Wants, Downloads, Library, Warnings, Trackers, Settings. |
| Search bar | `SearchBar` (UI) | | The UI's one field for finding a film or show by name. Not the Search stage. |
| Search row | `SearchRow` | | One result of a search by name, as the relay serves it. It has no overview; the rest comes with the Title's lookup. |
| Column table | `ColumnTable`, `Columns` (UI) | | A list's table whose columns keep set widths, so every table of one kind lines up. |
| Page head | `PageHead`, `ListHead` (UI), `ui/src/page-head.tsx` | | The top of a list, settings or form page: heading, one summary, actions, tabs below. Not a Title's or Want's poster head. |
| Frame | `Frame`, `Progress`, `MAX_FRAMES` (UI) | | One cell per Part on a Library card and a season's strip. Not a video frame. |
| Title card | `TitleCard` (UI) | | A Title drawn as its poster with its facts, state word and Frames, the same on the Library and Wants. |
| Kind mark | `KindMark`, `KindTag` (UI) | | A film's clapperboard or a show's television, in no color of its own. `KindTag` adds the word. |
| Type scale | `--type-*` (`style.css`) | | The font sizes a page may use. |
| Settings subpage | `SettingsPage` (UI), `ui/src/settings-homes.json` | `/settings/<page>` | One area of the UI's Settings, with the keys and Config kinds homed on it. |
| Organizer | `Organizer`, `ui/src/organizer.ts` | `/?organize` (the Library's Organize button) | The Library's table for marking many Titles for a new Profile, a Media path, Locked or a removal, then applying the marks as Tasks. |
| Tuner | `Tuner`, `TUNER_PATH` (UI), `ui/src/tuner.ts`; `release_rank`, `Engine::rank_releases` | `/settings/tuner` | The Settings page of `scoring`, each Tracker's points and every Profile, with held Titles ranked by the engine under what is tried. Nothing is saved until Save in Preview. |
| Preview | `previewed`, `Preview`, `PreviewDialog`, `previewRows` (UI); `Engine::tuning_work`, `TuningWork` | `settings_save`'s `plan`, `searches`, `replacements`, `unknown`, `ruled_out` | The dialog the Tuner's button opens: what a save would change, estimated from the store with no Tracker asked. |
| Mark | `Mark`, `Marks`, `MarksState` (UI) | | An Organizer row's change waiting for Apply: a Profile, a Media path, Locked, Remove, or a file's Replace, Ignore or Unignore. Kept only in the page. |
| Library Doctor | `doctor` (`bowerbird-library`), `Opened`, `FINDINGS_SORT` (UI) | `findings`, `/?organize&sort=findings` | The Organizer's check for wrong files: it scans every Media path, then shows each held file's Findings on its row. [process.md](process.md). |
| Finding | `Finding`, `FindingKind`, `doctor::findings`, `ListedTitle::findings`; UI `FindingWord`, `findingWords` | `finding`, `short`, `long`, `unreadable`, `no_audio`, `duplicate`, `found_minutes`, `listed_minutes`, `other` | One sign that a held file is the wrong one, worked out when listed and never stored: `short`, `unreadable`, `long`, `no_audio` or `duplicate`. |
| Ignored finding | `doctor::set_ignored`, `FileIgnore` | `finding_ignored`, `file.ignore`, `ignored` | A file whose Findings a person set aside. It is still listed, and reads Ignored. Not an Ignored path. |
| Replace (mark) | `doctor::ask_replace`, `FileReplace`, `warning::want_parts_again`, `FileMark` (UI) | `replace_asked`, `file.replace` | A person's ask to fetch one held file again, past Locked and the Upgrade threshold. The file stays until a new one passes every check. Not Choose. |
| Pick (row) | `picked` (UI) | | Organizer rows chosen to be marked together. Not Choose. |
| Listed Title | `ListedTitle` | `media_path_id`, `added_at`, `hdr`, `per_hour`, `target` | A Title as `title_list` serves it: its summary, its Media path, when its newest file arrived, and its files' HDR and size per hour. |
| Build | `bowerbird_core::build` | `version`, `commit`, `stamp`, `BOWERBIRD_VERSION`, `build::Version` | Which Bowerbird a binary is: its version, `X.Y.N`, and the commit it was built from. [release.md](../release.md). |

## Auth

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| User | `User`, `UserId`, `Email` | `user`, `user_id`, `email`, `user_add`, `user_list`, `user_set`, `user_remove`, `user.added`, `user.changed`, `user.removed`, `user_name` (what Activity called them: display name, else email; for `user.changed`, before the change) | Someone who signs in, known by their email. There are no roles. `user_name` is what Activity called them at the time. |
| Display name | | `display_name` | What the UI calls a User. |
| Sign-in method | `PasswordSettings`, `OidcSettings`, `AuthSettings::oidc_on`, `Auth::oidc_running`, `SignInMethods` | `auth.password.enabled`, `auth.oidc.enabled` | How people sign in: with email and password, OIDC, or both. `oidc_on` is the saved switch, `oidc_running` what started. [auth.md](auth.md). |
| Password sign-in | `PasswordSettings::enabled`, `Auth::password_sign_in`, `Auth::passwords_on`, `Claims::Ui` `by_oidc`, `Caller::OidcUser`, `WarningKind::PasswordSignIn` | `auth.password.enabled`, `password_sign_in`, `by_oidc` | Whether a password signs in or may be set. It can be off only while OIDC is on, and a password signs in while OIDC does not run. Its Warning is open while both are on. |
| Sign-in limit | `SignInLimit`, `PasswordSettings::tries`, `PasswordSettings::hourly_tries`, `AuthError::TooMany` | `auth.password.tries`, `auth.password.hourly_tries` | How many password sign-ins are tried, by everyone together. Kept in memory; OIDC has none. |
| DNS name | | `server.public_url` | The address people open Bowerbird at. OIDC and Let's Encrypt need it. |
| Allowed emails and domains | `OidcSettings::allows_someone`, `Auth::oidc_allows_no_one`, `WarningKind::OidcAllowsNoOne` | `auth.oidc.allowed_emails`, `auth.oidc.allowed_domains`, `oidc_allows_no_one` | Who OIDC signs in: an email in the first list or at a domain in the second. With both empty, nobody. |
| Redirect URL | `SIGN_IN_PAGE` | `/sign-in` | The DNS name plus `/sign-in`: where the OIDC provider sends the browser back. |
| Let's Encrypt | `LetsEncrypt`, `Certificates`, `CertificateState`, `CertificateWord`, `ScheduleName::Certificate` | `server.lets_encrypt.enabled`, `server.lets_encrypt_email`, `certificate` (Schedule and `system_info` field), `server.lets_encrypt.account`, `server.lets_encrypt.certificate` | Bowerbird getting and renewing its own certificate for the DNS name, and serving HTTPS on `server.listen`. States: Off, Requesting, Active, Failed. [lets-encrypt.md](lets-encrypt.md). |
| Setup | `SETUP_PATH`, `ANONYMOUS_PATHS` | `/auth/setup`, `/setup` | Creating the first User while none exists: the one write without a sign-in. |
| Credential | `Claims` | `credential`, `aud`, `kind` | A Session or a Token: a JWT under the Signing key plus its `credential` row. |
| Session | `SessionId` | `session` | One sign-in to the UI, for 30 days. |
| Signing key | `SigningKey` | `auth.session_signing_key` | The HMAC key every Session and Token is signed with, a Secret. |
| Token | `Token`, `TokenId` | `token`, `token_id`, `token_list`, `token_add`, `token_remove`, `token.added`, `token.removed` | An agent's sign-in, made by MCP login, as the User who allowed it. A metrics Token (`metrics_only`), made by `token_add`, only reads `/metrics` and never ends unless given a `lifetime`. |
| Token value | `TokenValue` | | A presented bearer JWT before it is verified. Never logged. |
| MCP login | `McpLogin`, `Agent`, `authenticate_agent` | `server.public_url`, `auth.token_lifetime`, `/authorize`, `/auth/consent`, `/auth/token`, `mcp_url` | How an agent gets a Token: MCP's own authorization flow, with Bowerbird as the authorization server. |

## Cross-cutting

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Event | `Event`, `EventId` | `event`, `event_id`, `name` | Something that happened, on the bus and in the event log. |
| Theme | `appearance::Theme`; UI `themes.json` | `theme`, `appearance.theme` | The set of colors every page is drawn in, one of a fixed list. |
| Release chosen, sent, placed | `Event::TitleMatched`, `TitleDownloadStarted`, `TitlePlaced` | `title.matched`, `title.download_started`, `title.placed` | One Event per Job step from Decide to Place. |
| Tracker failing | `FailingCause`, `WarningKind::IndexerFailing` | `indexer_failing`, `failing`, `failing_cause` | A Tracker that needs a person: the site refused it, or its Adapter no longer fits the site. Not a Refusal. |
| Tracker unanswered | `WarningKind::TrackerUnavailable`, `UNANSWERED_FOR`, `REFUSED_FOR`, `OperationError::unanswered`, `engine::unanswered` | `tracker_unavailable`, `unanswered_since` | A Tracker whose calls have had no answer since its last one. Its row reads Not answering at once; an hour of it raises `tracker_unavailable`, and so does a day of nothing but asks to wait. |
| Start tries | `bowerbird_core::start::tried`, `START_WAITS` | | An outside call right after a start, tried again after 5, 10, 20 and 40 seconds before it is a Warning, since a host's network may come up after Bowerbird. A refusal is not tried again. |
| Release refused | `Event::TitleRefused` | `title.refused` | A Refusal. |
| Shadow choice | `Event::TitleShadowMatched`, `Job::shadowed_at`, `JobRecord::shadowed_over`, `JudgedFrom`, `job::JUDGED_NOT_TAKEN` | `title.shadow_matched`, `shadowed_at`, `replaces`, `shadowed_over`, `judged again: not taken` | In Shadow, the Release a Job would fetch, recorded instead. The Job waits at Fetch until a new file for its Parts is on disk, and a better Release becomes a new choice that `replaces` it. Not Choose. |
| Download replaced | `Event::TitleDownloadReplaced` | `title.download_replaced`, `replacement` | A running Download removed and another Release started, in one Event. Its Release is refused, unless the cause is `bettered`. |
| Retired word | `Word`, `Word::Retired`, `record::decode_listed` | | A stored word an older build wrote that its enum no longer names. It reads, and is served, as its raw text. |
| Event log | | `event_log` | The `event` table. Rows are only added, but for Retention and one rewrite of old spellings at open. |
| Retention | `retention`, `Retention`, `Pruned`, `PruningSettings`, `Event::HistoryPruned` | `pruning.keep_activity`, `pruning.keep_jobs`, `history.pruned`, `oldest_at` | Deleting old Events and finished Jobs, by the `pruning.*` settings and the `pruning` Schedule. [wants.md](wants.md). |
| Schedule | `Schedule`, `ScheduleId`, `ScheduleName`, `Schedules`, `ScheduleDefault`, `SCHEDULE_DEFAULTS`, `ScheduleRef`, `ScheduleDefault::follows`, `ScheduleDefault::fixed`, `Follows`, `LAUNCH_WAIT` | `schedule`, `schedule_list`, `schedule_set`, `schedule_run`, `schedule.changed`, `follows`, `fixed` | One of the fixed timed jobs: `new_releases`, `search_again`, `stuck_downloads`, `library_scan`, `metadata_refresh`, `pruning`, `watch_sync`, `certificate`, `prowlarr_sync`, `list_sync`. The last four are on exactly while their feature is set up. `metadata_refresh` is fixed: always on, every hour. [schedules.md](schedules.md). |
| When | `Schedule::when`, `schedule::read_when` | `when` | How often a Schedule runs: a Span of at least `1m`. |
| Span | `Span`, `NotASpan` | `span` | A length of time as people write it, largest part first: `1w2d`, `6h`, `90s`. Every setting and served value that is a length of time is one, and its key names no unit. Not a tracing span. |
| Size | `Size`, `NotASize` | | A number of bytes as people write it, in powers of 1,000: `700MB`, `40GB`, `1.5TB`. A measured one is rounded to three digits. |
| Rate | `Rate`, `NotARate` | `rate`, `per_hour` | A Size per hour of running time, `1.8GB/h`: what a Level measures. Not a Rate limit, and not a bitrate (`Mb/s`). |
| Percent | `Percent`, `NotAPercent` | `percent` | A number with `%`, `10%`: every setting that is a share. |
| Frequency | `Frequency`, `NotAFrequency` | `frequency` | A count per Span, `6/m`, `1000/d`, `1/2h`: every setting that is a count per time. Not a Rate. |
| Schedule run | `ScheduleRun`, `ScheduleRunId`, `Outcome`, `Event::ScheduleRan`, `Nudge::Schedule` | `schedule_run`, `schedule.ran`, `running_since`, `outcome` | One run of a Schedule. |
| Run cause | `RunCause`, `RUN_CAUSE_LABEL` | `cause`, `first_tracker`, `watch_sync_on`, `watch_sync_off`, `lets_encrypt_on`, `prowlarr_saved`, `list_saved` | What started a Schedule run that neither its time nor a Caller started. Pages say Tracker, Sync on, Sync off, Let's Encrypt on, Prowlarr saved, List saved. |
| Onboarding | `OnboardingState`, `Event::OnboardingSkipped`, `ONBOARDING_PATH`, `onboarding::unfinished`, `closedBySetup`, `stepMark`, `STEP_MARK_WORDS` | `onboarding_get`, `onboarding_skip`, `onboarding.skipped`, `unfinished`, `/start` | The steps after Setup: Import, Download client, Media paths, Scan, Trackers, then Complete, which ends it. No other page opens before that. Until there is a Media path or it ended, what it has not set up raises no Warning. |
| Logged event | `LoggedEvent` | | An Event with its log `id` and `happened_at`. |
| Event bus | `EventBus` | `event_bus` | The in-process broadcast of Logged events, after commit. |
| Sink cursor | `SinkName` | `sink_cursor` | The last Event a Sink is done with. |
| Sink failing | `Event::SinkFailed`, `SinkStatus` | `sink.failed`, `sink_list`, `failing`, `failed_at` | A Sink that could not send. |
| Nudge | `Nudge` | `nudge` | A hint on the bus that something changed without an Event. Never logged. One a page may have missed becomes a `reload`. |
| Live stream | `LIVE_PATH`, `LiveMessage`, `Hub` (UI) | `/api/v1/live` | The server-sent events the UI reads: Logged events, Nudges and `reload`. |
| Outlets | `Outlets` | | What `serve` runs beside the registry: the Sinks and the Live stream. |
| Jellyfin sink | `JellyfinSink`, `JellyfinSinkId` | `jellyfin_sink` | A Sink that tells Jellyfin which folders changed. Pages call one a Jellyfin server. |
| Watch data | `WatchData`, `WatchHistory`, `watched::store` | `watched`, `sync_watch_data`, `watch_sync`, `unwatched` | What a player last said was watched of a Title. The Library's Never watched filter and Last watched sort read it. Not `bowerbird_metadata::Watched`, a wrapper around the Metadata source. |
| Jellyfin test | `Jellyfin::reach`, `Reached` | `jellyfin_test` | One call to each Jellyfin sink with its key, answered in the Client state's words. `wrong_app`: something else answered. |
| Plex server | `PlexServer`, `PlexServerId`, `Plex` | `plex_server`, `url`, `token` | A Sink that tells Plex which folders changed, and a Plex that Bowerbird reads Watch data from. Its token is a Secret under `plex_server.<id>.`. |
| Plex test | `Plex::reach`, `Reached` | `plex_test` | Whether each Plex server answers with its token, in the Client state's words. `wrong_app`: something else answered. `wrong_path`: a path mapping points into none of its libraries. |
| Script | `Script` | `source` | The Rhai code in an Adapter's `source`. |
| Script host | `ScriptHost`, `ScriptLimits` | `script_host` | Compiles Scripts and runs them under limits. |
| Host function | `host_functions`, `HOST_FUNCTIONS` | | A Rust function the Script host hands to Scripts: their only way to reach outside. |
| Entry function | `ScriptFunction` | `function` | The Script function a caller names. |
| Settings | `Settings` | `settings` | How the process runs: `settings.yaml`, then the environment, which wins over it, then `--log-level`, which wins over both. [settings.md](settings.md). |
| Settings section | `SettingsSection`, `<Area>Settings` | | Part of the Settings under its own top-level key. |
| Matching settings | `MatchingSettings` | `matching` | The switches of the checks that refuse a wrong Release or file, each on unless set. Matching by id, name and year has none. Not the Match or the Matcher. |
| State folder | `Folders::state` | `/state`, `--state-folder` | The database, `config/`, `settings.yaml` and `bowerbird.lock`. |
| State lock | `StateLock` | `bowerbird.lock` | A lock `serve` takes on a file in the State folder before it touches anything there. A second `serve` on the folder ends at once. `bowerbird secret` does not take it. |
| Secret | `Secrets`, `SecretName`, `Plaintext`, `Event::SecretSaved`, `Event::SecretRemoved` | `secrets`, `secret_list`, `secret_remove`, `secret.saved`, `secret.removed`, `<name>.sealed`, `bowerbird secret` | A value sealed at rest, one `.sealed` file each. A field holds its name or, left empty, uses the one under its own key. [secrets.md](secrets.md). |
| Secrets key | `KEY_FILE` | `/key/key`, `--key-folder` | The AES-256 key that seals and opens every Secret. |
| Secret input | | `writeOnly` | An Operation input sent, never answered back. |
| URL field | `url_field::check` | `url`, `qbittorrent.url`, `server.public_url`, `auth.oidc.issuer` | An address held in Config or settings: http or https, no userinfo, query or fragment. |
| Effective settings | `Effective` | | The Settings after every section is claimed. |
| Origin | `Origin`, `Settings::set_by_flag`; UI `originMark`, `StateMarks` | `origin`, `origins` | Where a setting's value came from: default, file, environment or flag. A form shows Default, File, or Pinned for the last two. |
| Pinned | `Field::pinned`, `Effective::pinned`, `SettingsSection::PINNED`; UI `PinnedText` | `pinned` | A setting the environment or a flag sets: no save changes it. Not the Title's Locked. |
| Saved settings | `SavedSettings`, `SETTINGS_FILE`, `Event::ConfigUpdated`, `Exit::Restart` | `settings_get`, `settings_save`, `settings.yaml`, `config.updated`, `restarting` | Settings, Config and Secrets changed through `settings_save`. |
| Restart hold | `RESTART_HOLD`, `Nudge::Restarting`, `SavedSettings::restart_in` | `restart_in`, `restarting` (Nudge), `started_at` (`system_info`) | The 3 seconds between a save that needs a restart and the restart, counted down on every open page. |
| Restart line | `RestartWatch`, `useRestartLine`, `restarted` (UI) | | The line under the header on every open page while Bowerbird restarts: the countdown, "Connecting…", "Offline" and "Back online". |
| Unknown key | `UnknownKey`, `drop_unknown` | | A key no Field names, in a file or a `BOWERBIRD_*` name. It stops the start. |
| Needed setting | `Need`, `SettingsSection::needs`, `SettingsNeeded`, `WarningKind::SettingNeeded` | `setting_needed` | A setting that a feature which is on lacks. The feature stays off, and a Warning names the key. |
| Live section | `Live`, `Settings::section` | | A Settings section's value in force. A save changes it at once, unless it changes a Restart key. |
| Restart key | `SettingsSection::RESTART`, `Field::restarts` | `restarts` | A setting that only a restart of `serve` applies, with why. |
| Field | `Field`, `Shape`, `fields_of` | `fields`, `shape`, `pinned`, `restarts`, `description`, `example`, `x-order` | One key of a settings section or Config kind as an input sees it. |
| Draft | `DraftProvider`, `useDraft`, `ui/src/draft.ts`, `OwnEdit` (UI) | | The unsaved edits of a Settings subpage or a list item's form. An `OwnEdit` is one the page saves by its own operation. |
| Item form | `Dialog`, `DraftDialog`, `FormPage`, `DraftPage` (UI) | `/settings/trackers/<id>` | What a list's Add and Edit open: a dialog for a few fields, or a page for a thing with sections. |
| Modal | `Modal`, `ui/src/modal.tsx` (UI) | | The one shell every dialog opens in. It holds the keyboard until it closes. |
| Confirm | `Confirm`, `ConfirmDialog`, `useConfirm`, `KEEP_LABEL` (UI) | | The dialog a dangerous action asks first: what is lost, the action, then Cancel, or Keep where the action itself cancels. |
| Panel | `useFocusBack`, `ui/src/panel.ts`, `MetadataSearch` (UI) | | What a button opens in the page, not over it. Closing it gives focus back to its opener. Not a Modal. |
| Store | `Store` | `store` | The one SQLite file holding state and the event log. |
| Tables | `Tables`, `TABLES`, `Tables::at_open` | `tables.sql` | One area's `CREATE ... IF NOT EXISTS` statements, run at every open. `at_open` then rewrites what an older build stored. |
| Document | | `body` | A table whose row is an id, a few fixed columns and `body`, its Record as JSON. |
| Record | `record::encode`, `record::decode`, `ScheduleRecord`, `UserRecord`, `RateLimitRecord`, `JobRecord`, `StepRecord`, `CollectedRecord`, `MatchAttemptRecord`, `FeedRecord`, `TitleRecord`, `PartRecord`, `WantRecord`, `WarningRecord`, `SignInHoldRecord`, `CompareRecord` | | The struct a Document's `body` holds. |
| Config | `Config` | `config` | The declarative files agents manage through `settings_save`. Crate `bowerbird_settings::config`. |
| Config kind | `ConfigKind`, `KindItems` | `kind` | One sort of Config item, e.g. `library`. Not a media Kind. |
| Config item | `Item`, `ConfigItemId`; UI `ItemTrouble` | `item`, `id` | One file in a Config kind's folder; its id is the file name. One that does not load reads Invalid, or Not valid YAML. |
| Kind receiver | `KindReceiver` | | A kind's valid items, replaced on every save that touches it. |
| Plan, apply | `Commit` | `plan`, `applied` | A dry run that answers what a change would do, then the change. |
| Config change | `Change`, `Written`, `ConfigChange`, `changed_fields`, `ChangedValue`, `changed_values` | `config`, `changes`, `config.updated`, `changed`, `values` | An item to create, replace or delete, and its record in `config.updated`. `changed` holds the fields an update changed, `values` each one before and after, with a Secret field's left null. |
| Save items | `SaveItems`, `InSave` | | A save's items as a kind's check sees them, before they are written. |
| Config action | `ConfigAction` | `action` | `create`, `update` or `delete`. `reset` is only in older Events. |
| Validation error | `ValidationError`, `ItemError`, `SaveFieldError` | `errors`, `field` | Why an item is refused, naming the field. |
| Observability | `Observability`, `LogLevel` | `server.log_level`, `server.metrics.enabled` | Logs and metrics. |
| Log level | `LogLevel` | `log_level`, `--log-level` | The lowest level of Bowerbird's own lines written: `debug`, `info`, `warn`, `error` or `fatal`. Not a Profile's Level. |
| Gauges | `SetGauges`, `ScrapeRecorder`, `<area>::gauges::set` | `/metrics` | Metrics read from the store or memory at each scrape. [metrics.md](../metrics.md). |
| Metrics switch | `ServerSettings::metrics`, `MetricsSettings` | `server.metrics.enabled` | Whether `/metrics` serves; off, it answers 404. |
| Health probe | | `/livez`, `/health` | Unauthenticated liveness and store checks. |
| Memory cache | `MemoryCache` | `memory_cache` | Values kept in the process, lost at a restart. |
| File cache | `FileCache`, `past_the_cache`, `is_past_the_cache` | `file_cache` | Responses fetched from outside, kept on disk by URL until they expire. A call inside `past_the_cache` asks the service and stores its answer. |
| Caches | `Caches` | `cache_stats`, `cache_clear` | Every Memory cache and File cache, by name. |
| Cache usage, cache kind | `CacheUsage`, `CacheKind` | `caches[]`, `kind` | One cache's row in `cache_stats`; `memory` or `file`. Not a media Kind. |
| HTTP client | `HttpClient` | `http` | The one outbound client. Not a Download client. |
| Rate limit | `RateLimit`, `RateLimitKey`, `bowerbird_relay::limit::RateLimit` | `rate_limit`, `calls`, `at_once`, `daily` | How often Bowerbird may call one service. The relay keeps three per source: calls, searches and builds. |
| Proxy | `Tracker::proxy`, `HttpClient::through` | `proxy` | An HTTP proxy one Tracker's calls all go through, `http://host:port`. Bowerbird never reads the proxy environment variables. |
| Fixture | `bowerbird_http::testing::scrub`, `SCRUB_RULES` | | A response from an outside service saved for tests: recorded, written by hand, or synthetic, as the README beside it says. A recorded one goes through the scrubber first. |
| Key scan | `bowerbird_http::key_runs`, `KeyRun` | | Finds what looks like a key: runs of 16 or more letters and digits, with at least one of each. It says where and how long, never the value. |
| Client category | | `qbittorrent.category`, `transmission.category`, `deluge.category`, `rtorrent.category` | What the download client files Bowerbird's Downloads under: a category in qBittorrent, a label in Transmission, Deluge and rTorrent. Not a Category. |
| Path mapping | `PathMapping`, `map_prefix` | `path_mappings`: `path_in_bowerbird` and `path_in_client`, `path_in_jellyfin` or `path_in_plex` | A prefix swap between Bowerbird's paths and an outside service's. |

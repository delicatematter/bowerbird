# Vocabulary

One name per concept. Use these spellings in types, modules, operations, tables, settings and docs. A new concept gets a row in the PR that introduces it; an existing concept never gets a second name. A row names the concept; what an operation does is in its description.

Columns: the term as prose uses it, the Rust type, and the `snake_case` form for tables, columns, JSON fields, operation names and settings keys. A blank cell means the obvious form (`Want`, `want`).

## Case on pages

Text a person reads is sentence case, and a product noun keeps its capital wherever it stands (ui.md, "One case rule on pages"). A concept a person names in passing (download, rule, scan) is a plain word. `ui/scripts/copy-check.mjs` reads both rows.

| Case | Words |
|---|---|
| Product noun | Adapter, Event, Feed, Job, Level, Library, Media path, Profile, Refusal, Release, Schedule, Secret, Shadow, Tag, Task, Title, Token, Tracker, User, Want, Warning |
| Plain word | client secret, download, download client, episode, file, film, folder, key, log level, metadata source, rule, scan, season, setting, show, state, user name |

## Model

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Id | `WantId`, `bowerbird_core::id`, `made_at` | `id`, `<entity>_id` | What names a stored thing: `<entity>_<17 letters and digits>`, sorting by creation; `made_at` reads when it was made. Things defined in Config are named by their file. |
| Want | `Want`, `WantId`, `WantDetail`, `ListedWant`, `WantSort`, `want::StateCount` | `want`, `want_id`, `by_state`, `summary` | A Title's one request, for its whole life: a Scope, under the Title's Profile. `WantDetail` is a Want as `want_get` serves it; `ListedWant` is one as `want_list` serves it, with its Title's `summary` (a `TitleSummary`). Crate `bowerbird-wants`, with Titles, Parts and Warnings. |
| Change | `engine::Changed` | `change` | What a write changed and did, in a few words, on its Event and its answer; null when nothing changed. On a plan, what saving would log. A write without one says why in `EXEMPT` (`repeats.rs`). Not a Config change. |
| Not searched | `NotSearched` | `not_searched`, `no_tracker`, `not_matched`, `read_only`, `no_place`, `canceled` | Why a Want's Parts cannot be searched now. `canceled` is answered only by `want_search`; a canceled Want's state already says Canceled. |
| Unplaceable | `Unplaceable`, `UnplaceableOf`, `NoMediaPath`, `no_media_path_at_all`; UI `NO_MEDIA_PATH_LABEL` | `unplaceable`, `no_media_path` | A Title whose files have nowhere to go: its Media path is read-only (never in Shadow), or no Media path takes it, which happens only while a Default is missing or the Library has no Media path. Nothing is added, searched or placed for it. Its Want is `read_only` or `no_place`. |
| Move to | `Engine::move_title`, `Engine::move_file`, `TitleMoveOutput`, `MoveFile`, `MoveMethod`, `MoveRefused` | `title_move`, `title_moved`, `move`, `rename`, `copy`, `by_rules`, `offered` | A person's ask to move one Title's folder to another Media path, queued as one move Task per file: each renamed on one filesystem, copied and checked to another. Its refusals: Shadow, Busy, Not mounted (`absent`), Read-only, Overlap, Taken, No room, Other kind (the destination takes only the other Kind), Shared folder, Loose (a file at the Media path's root), Split (files in two folders or Media paths: no one folder to move), Changed (the files differ from the plan's; not `engine::Changed`). |
| Held | `TitleSummary::held`, `want::IN_LIBRARY` | `held` | A Title with at least one live media file: what the Library is (#340). |
| Removed | `Title::removed`, `Known::removed`, `Known::kept` | `removed`, `removed_at`, `title_remove`, `title_removed`, `files_not_found`, On disk | A Title taken out of the Library: hidden from lists (search finds it as Removed, with Add) and never taken in again by a scan or an Import. Asked for again, or a Want matched to it, it is brought back and adopts at once the files it left on disk that are still as recorded (`kept`, On disk: how many of its files a scan saw on disk). |
| Title | `Title`, `TitleId`, `TitleSummary`, `PartCounts`, `TitleSort` | `title`, `title_id`, `title_list`, `title_get`, `metadata_at` | The film or show a Want points at, or one a scan adopted. `TitleSummary` is a Title with its `PartCounts` as `title_list` and `title_get` serve it. Filled (`want::filled_titles`): `metadata_at` set, a source filled it in, Want or not. `first_file_id` (stored, not served) keeps its oldest media file id for Recently added. `TitleSort` `released` is newest first by the day it first came out. |
| Poster | `Title::poster`, `TitleMetadata::poster` | `poster` | An image URL for a Title, as the Metadata source gives it. |
| Genre | `Title::genre`, `TitleFacts::genre` | `genre` | A Title's main genre: the Metadata source's first, as it words it, from the same `genres` the Classifier tags. |
| Rating | `Rating`, `Title::rating`, `TitleFacts::rating` | `rating` | The Metadata source's users' score for a Title, out of 10 to a tenth; absent when the source gives none or nobody voted. |
| Votes | `TitleFacts::votes` | `votes` | How many people rated a Title at the Metadata source: how well known it is. Search ranks by it. |
| Name languages | `TitleFacts::name_languages` | `name_languages` | How many languages a Title's name is translated into at the Metadata source, not audio Languages. Stands in for Votes where the source counts none (TheTVDB). |
| Warning | `Warning`, `WarningId`, `WarningKind`, `WarningAnswer`, `WarningDetail`, `warning::Subject`, `warning::Answered` | `warning`, `warning_list`, `warning_get`, `warning_answer`, `warning_raised`, `warning_answered`, `warning_closed` | Something a person should decide about one Title, Media path, Metadata source, Tracker, the download client, the Library's placement rules for films or shows, the Library's Titles' stored metadata, Sonarr's or Radarr's history in Shadow, a key in a settings or Config file, an environment variable for a Secret field, or password sign-in; open until answered or settled (a `file_incomplete` answered `want` stays open until its new file is placed or its file is gone or whole; canceling the Want leaves it open), while work carries on. Kinds: `still_wanted`, `file_gone`, `videos_beside`, `scan_refused`, `metadata_unavailable`, `indexer_failing`, `read_only`, `client_unavailable`, `parts_unlisted`, `no_media_path`, `file_incomplete`, `not_merged`, `tracker_unavailable`, `history_unreadable`, `unknown_key`, `metadata_expired`, `relay_too_old`, `save_path_overlap`, `password_sign_in`, `no_match`. |
| Expired | `WarningKind::MetadataExpired`, `title::METADATA_LIMIT` | `metadata_expired` | A Title whose stored metadata (`metadata_at`) is older than six months, the most TMDB's terms allow. |
| Described | `title::DESCRIBED`, `want::forget_removed`, `event_log::forget_described_before` | | What a Metadata source describes a Title with beyond what names it: poster, aliases, show type, status, genre, rating. No Event stores it; Retention drops it from a removed Title and an older Event past `title::METADATA_REFRESH_AGE`. |
| Dismissed | `Dismissal`, `Warning::dismissed` | `dismissed`, `warning_dismiss`, `warning_dismissed` | A Warning set aside, with who and when: left out of the navigation's Warnings count and the Warnings page's list; still open and answerable. |
| Restored | `Event::WarningRestored` | `undo` on `warning_dismiss`, `warning_restored` | A dismissed Warning a person brought back. |
| Hard error | `HardError`, `HardErrorKind` | `hard_errors` (`system_info`), `download_client`, `media_paths`, `media_path_defaults`, `trackers`, `missing`, `client` | A state in which Bowerbird cannot do its work until a person fixes something: the download client unavailable, every Media path Absent or read-only (or none set), a Default missing, or no Tracker on and working. Read off open Warnings and Config, never stored. `client` is the Client state its Warning holds, so the banner and Downloads read one word. Not a Warning. |
| Tag | `Tag`, `TagOrigin`, `TitleTag`, `Title::tags`, `Tag::MAX_CHARS`; UI `tagOf` | `tag`, `tags`, `origin`, `tag_list`, `tag_add`, `tag_remove`, `tag_added`, `tag_removed` | A plain lowercase word about a Title (`standup`, `1990s`), words joined by `-`; one a person adds holds at most 40 characters; its origin is `classifier`, `added` (by a person, an agent, an Import or a scan) or `removed`. Not a setting's Origin. |
| Classifier | `bowerbird_core::tag::classify`, `TitleFacts` | `facts` | What gives a Title its Tags from its Kind, year and metadata facts, never a country, studio or network. The Kind gives only `film` or `show`. It never gives a Numbering Tag; `tag::suggested` offers those. |
| Alias | `Title::aliases`, `TitleMetadata::aliases` | `aliases` | Another name a Title is known by, in Latin script, including a name it had before the source renamed it; a Release under any of them is the Title's. |
| Language name | `LanguageName`, `Title::language_names`, `TitleMetadata::language_names`, `Title::names_counted`, `Languages::counts_name` | `language_names` | An Alias or translation with the language its source tags it with; `language` absent for a tag naming none Bowerbird knows. Under `matching.skip_names_in_other_languages` it counts only in the Title's own language, one on Languages, or English; an Alias with none counts always. |
| Qualifier | `title::split_qualifier`, `title::without_year`, `title::name_and_year`; UI `withoutYear`, `nameAndYear` | | The year or country in brackets a source adds to tell same-named Titles apart ("Copper Street (US)"); optional in a release name, which must not give another. |
| Part | `Part`, `PartId` | `part`, `part_id` | One thing to acquire: the film itself, or one episode. |
| Kind | `Kind` | `kind` | What sort of media a Title is, `film` or `show`; supplies parsing and naming. A show's Numbering comes from its Tags. |
| Season | `PartGroup`, `DatedPart`, `TitleSeason` | `season`, `seasons` | A number on a Part of a show; `0` holds specials. `PartGroup` is a season in `want_get`, `TitleSeason` one in `title_get`. |
| Year season | `engine::by_year`, `bowerbird_parser::YEARS` | | A Season numbered by its year (1900 or later), named `S1933` in Releases with no episode number, so it is searched whole, even for one episode. |
| Number | | `number`, `numbers` | A Part's place within its season (the `05` of `S02E05`). |
| Part number | `PartNumber` | `{season, number}` | Where a Part of a show sits, e.g. S01E04, before the Part exists. |
| Scope | `Scope` | `scope` | Which Parts of a Title a Want covers: a Selection, `future` and `specials`. Parts outside, and Parts whose file is gone, are `skipped`. |
| Selection | `Selection` | `selection` | The Parts known now that a Scope takes: `"all"`, or chosen seasons, Part numbers and `seasonless` (every seasonless Part). |
| Future | `Scope::future` | `future` | Whether Parts announced later join a Want's Scope: the show page's "Get new episodes". |
| Specials | `Scope::specials` | `specials` | Whether season 0 joins `"all"` and `future`. |
| Announced | `Announced` | | When a Part became known: `Before` (the Selection decides), `Later` (future decides) or `First` (a show's first listing, when it listed no episode before: either decides; `Announced::given` picks it). |
| Held scope | `WantRecord::held_scope`, `want::held_scope`, `want::is_held_scope` | `held_scope` | A Want's Scope made from the Parts its Title holds (2.11, Adopted Profile), not set by a person since. A Scope a person sets whole (Re-scope, a pick) clears it; a Widen keeps it. |
| Left out | `decide::LeftOut` (`ByHand`, `ByNobody`) | | A `skipped` Part outside its Want's Scope: by nobody under a Held scope, else by hand. Only one left out by hand keeps a season pack out of an upgrade (4.4); such a pack is ruled out as `left_out`. |
| Re-scope | `Rescoped`, `PartChange` | `want_rescope`, `want_rescoped`, `unskipped`, `skipped` | Setting a Want's Scope: Parts move between `skipped` and their real state. |
| Profile | `Profile`, `ProfileId` | `profile`, `profile_id`, `warnings` | Named quality preferences on a Title: Levels best first, `choose_after`, `tolerance`. [choosing.md](choosing.md). |
| Level | `Level`, `LevelResolution`, `Fit`, `Level::takes_largest` | `levels[]`, `level`, `largest` | One rung of a Profile: a resolution and a range of Rates, `min` and `max`, with an optional `target`. Shown 1-based, counted from 0 in code. |
| On target | `Fit::on_target`, `CompiledProfile::off_target` | `on_target`, `off_target`, band | Within the Profile's `tolerance` of its Level's target. It decides when a Want is done, never whether a file is replaced (#2756). |
| Choose after | `Profile::choose_after`, `CompiledProfile::choose_after_seconds` | `choose_after` | How long after the first better release a Feed brought was published Bowerbird collects before it chooses. A search chooses at once. |
| Choosing | `Job::choosing`, `Job::choose_at`, `job::Collected`, `WantDetail::choosing`, `Choosing`, `CollectedRelease`, `StepDetail::Choosing` | `choosing`, `choose_at`, `collected_release`, `collected`, `indexers`, `rate` | A Job whose Feed brought something better than what is held (`JobRow::fed`). It collects Releases until `choose_at`, then picks one. The stored step detail keeps its old name, `collecting`; a stored collected Release keeps `bytes_per_hour`. |
| Unchosen, Chosen | `decide::Holder`, `job::holders`, `job::take_from`, `StepDetail::TakenOver`, `JobTakenOver` | `step aside`, `taken_over` | How a running Job holds a Part. Unchosen: at Search or Decide, Choosing or not; another Job's season pack or a Pick Release takes the Part. Chosen: past Decide, a Shadow choice too; the Part stays, except when a Pick Release replaces its Download or its Shadow choice. |
| Running time | `Running`, `PartMetadata::running_minutes`, `Measured` | `running`, `running_minutes` | A Part's length, or a held file's own as its container gives it; sizes are measured per hour of it. Served as a Span, `running`; `profile_check` serves `running.length` beside `running.assumed`; a stored record keeps `running_minutes` (settings.md); `title_search`'s `running` asks for each film result's (8.14). |
| Tolerance | `Profile::tolerance` | `tolerance` | How far from the target still counts as On target. The range it spans around the target is the band, and the tolerance is the band's width; a file inside it is On target (#2106). |
| Library | `Library`, `LibraryId` | `library` | The one catalog of everything Bowerbird holds (invariant 1), and its Config item `config/library/library.yaml`. |
| Library config | `LibraryConfig` | | The Library as Config holds it now, with the Own folders no Media path may overlap. Not the Library's Config item. |
| Adopted Profile | `Library::adopted_profile`, `Library::adopted_follow`, `want::ask_held_in` | `adopted_profile`, `adopted_follow`, `profiled` | The Profile of the Want a scan gives a Held Title nobody asked for that is not Locked, over the Parts it holds; `adopted_follow` is a show's `future`. |
| Locked | `Title::locked`, `want::set_locked_in`, `want::locked_chosen`, `want::kept_as_is_of_titles`, `want::is_kept_as_is` (a Pick Release or Locked) | `locked`, `locked_chosen`; stored as `never_upgrade`, `never_upgrade_chosen` | A Title whose held files are kept: no Release replaces them, but an Incomplete file a person wants again (`want` on its `file_incomplete`) or marks Replace (`file.replace`) is; its Part is not held while only that file is live (`media_file::holds_whole`) ([why](process.md#want-it-again-on-an-incomplete-file-leaves-its-warning-open)). It keeps its Profile, so missing Parts are still fetched under it. A person's (`locked_chosen`) stands against an Import; an Import's follows the source's upgrades switch. The stored keys keep their old spelling so old rows read; served and shown it is Locked. |
| Media path | `MediaPath`, `MediaPathId`, `MediaPathTitles` | `media_paths`, `media_path_id` | A place on disk the Library spans; the Library lists them in order, and the Library page has a tab for each. Settings draws them as a column per Kind (`MediaPaths`); one with no rule that is no Default reads Takes nothing new (`NOTHING_NEW_LABEL`). A Title is under the one the Media path choice gives it. |
| Absent (Media path) | `Absent`, `absent`, `MediaPaths::absent`, `Located::absent` | `absent`, `files_absent` | A Media path that may be a drive not mounted: its folder does not exist or does not read, or lists only hidden names and dangling symlinks while media files are recorded there. The scan, the Guard, title removal and the Import all ask `absent`; nothing in an absent Media path is written or removed, and its files are counted gone only when a scan of an empty one has `confirm_gone`. While an empty one is refused, a video elsewhere that fits one of its records is not adopted. Empty with nothing recorded is present; to an Import, a file Radarr or Sonarr names there is recorded. The scan gives it as a Scan refusal. |
| Placement rule | `PlacementRule` | `placement`, `kind`, `tags` | A Kind and Tags a Title must all have to match it. A Media path's `placement` and a Tracker's `searching.used_for` are lists of them. Not a Placement, and not a Rule of the Rule chain. |
| Catch-all (of a Kind) | `Library::catch_all`, `Library::untagged_goes_to` | `takes_untagged` | The first Media path with a placement rule naming that Kind and no Tag: where a film or show no narrower rule takes goes. None: such a Title goes to the Default, or nowhere while one is missing. `takes_untagged` names the Kinds whose untagged new Title goes to a Media path, Catch-all else Default; a Default card reads Covered when it names another Media path (`MediaPaths`). |
| Default (Media path) | `Library::default_for`, `Library::missing_defaults`, `MediaPathReason::Default`, `DefaultCard`, `everyOther` | `default_for_films`, `default_for_shows`, `default_for`, `default` | Where a film, or a show, goes when no placement rule takes it. One Media path may be both. A save with Media paths needs both; until both are set, such a Title has no Media path. Not `default_media_path`, the old key a start rewrites away. Not the New Want Profile the UI calls Default. |
| Covered (Media path) | `Library::covered_by`; UI `COVERED_LABEL` | `covered_by` | A Media path every one of whose placement rules an earlier Media path's rule takes first: no new Title goes there by rule. A pick still goes there, and its files stay. A default (once both are set) is Covered only when another Media path is the Catch-all of each Kind it is the default for. |
| Media path choice | `media_path_choice::choose`, `MediaPathChoice`, `MediaPathReason`, `TitleMediaPaths`, `MediaPathOffer` | `placement_explain`, `matches`, `rule`, `reason`, `media_paths` | Which Media path a Title's files go to: where they already are, else the pick, else the first with a placement rule it matches, else the Default for its Kind. |
| By rules (trace) | `media_path_choice::by_rules`, `ByRules`, `PlacementStep`, `PlacementVerdict`, `Landing`, `LandsBy`; UI `ExplainPanel`, `EXPLAIN_LABEL` | `by_rules`, `steps`, `verdict` (`takes`, `lacks`, `not_reached`), `default`, `lands` (`tag`, `kind`, `default`), `folder` | The Media path choice for a new Title, its files and pick set aside, step by step: each Media path with a rule for its Kind in order, then the Default. What Move to's `by_rules` names and Settings > Storage's Explain… draws. |
| Media file | `MediaFile`, `MediaFileId`, `Header` | `media_file`, `media_file_id`, `running_seconds`, `width`, `height`, `headers_read`, `tracks`, `color_stated`, `read_failed`, `hdr_unread` | A file in a Media path that stores a Part. Its Header is its stored length and picture size. `tracks`: the `Tracks` its last read of headers that worked found; absent before a Build that reads them. `headers_read`: the Build that last read its headers and the file's modified time then. `color_stated`: that read stated a color fact or was silent (`Color::silent`), so no HDR is proven. `read_failed`: the last read of its headers failed; a second failure in a row stores the cause in `unchecked`. `MediaFile::hdr_unread`: no HDR recorded and no read of its headers stated a color fact or was silent, so whether it has HDR is not known; a placed file counts as read only when Verify read it (`unchecked` absent, #2583). |
| Judged size | `MediaFile::judged_bytes` | `judged_bytes` | What a Level measures a media file by: a placed file's share of its Release's size, an adopted file's own bytes. |
| Piece | `Piece` | `piece` | One file of a film stored in several (`cd1`, `cd2`, or `CD1/`, `CD2/` folders). An episode in pieces is refused, and so is one disc alone unless it runs the whole listed length. |
| Tracker | `Tracker`, `tracker::Site`, `tracker::Searching`, `IndexerId` | `tracker`, `indexer_id`, `name` | What is configured: one site, its Secrets under `tracker.<id>.`, its Adapter, its Rate limit, its Seeding rule and any Proxy. Config kind `tracker`, its keys under `site`, `adapter`, `rate_limit`, `seeding` and `searching` as its page's sections. `site.on: false` switches it off: Bowerbird never calls it, and keeps its item and Secrets. `indexer_id` is the Tracker's id wherever a record or answer carries it; `name` is its Adapter's site name, else its id. The old word also stays in `IndexerId`, the Warning kind `indexer_failing` and the metric names. |
| Used for | `Tracker::used_for`, `IndexerProtocol::used_for`, `kinds_used_for` | `searching.used_for`, `used_for` (an `adapter_list` entry) | The Titles a Tracker is searched for, its Feed counts for and a Job chooses from, as Placement rules narrowing the Kinds its Adapter searches. None: every Kind its Adapter searches (`adapter_list` serves them as `used_for`). `Tracker::used_for` applies both. |
| Tracker points | `Tracker::points`, `TrackerOrder`, `TrackerOrderOf`, `Provenance` (each side's Tracker and number) | `searching.film_points`, `searching.show_points`, `tracker` (score part) | A Tracker's number for films and its number for shows, signed, 0 unless set. Adds to the score of each Release it lists for the Title's Kind, and to a file it gave (4.11). Replaced `preferred_for` (#2657). |
| Passed over | `FeedReject::passed_over` | `passed_over` | A Feed's Release for a Title its Tracker is not used for: never judged, kept so Compare reads it as ruled out. |
| Indexer | `Indexers` | | The service inside Bowerbird that answers a query with Releases from a Tracker, and follows its Feed unless turned off. Never shown on a page. |
| Release | `Release` | `release` | One offering found by an Indexer; may hold several Parts. |
| Rank | `Rank`, `Rank::collected`, `DecidedBy`, `ChosenWhy` | `decided_by`, `why` (`release_chosen`) | How Decide orders acceptable Releases, best first: Level, language, Score, then size, Revision, seeders and Tracker priority (4.3). `decided_by` is `score` when the Score decided. A `release_chosen` event carries it with the acceptable count as `why`, none for a person's pick. |
| Points | `Points`, `Point`, `PointsOf`, `CompiledProfile::with_points` | `engine.points`, `full_season`, `upscaled`, `multilanguage`, `recorded_from_tv`, `hdr`, `dolby_vision`, `hdr10_plus`, `dolby_vision_alone`, `on_target` | The signed number each row of a Score adds, set in Settings and read live; 0 turns a row off. Not a Profile field: one scale for every Profile (#2657). The Tuner heads them Scoring; the key stays `engine.points`. |
| Score | `Score`, `ScorePart`, `CompiledProfile::score`, `Score::replaces` | `score` (`total`, `parts[]` of `point`, `points`), `next_score` | The sum of the Points that apply to a Release or a held file, with its parts by key. Inside a Level and language the higher ranks first; it replaces a held file only when at least the Minimum increase higher. Served on each ranked Release, both sides of a Comparison and a `chosen` step. |
| Minimum increase | `MinIncrease`, `MinIncreaseOf`, `CompiledProfile::with_min_increase`, `EngineSettings::min_increase` | `engine.min_increase` (`film`, `show`) | How much higher a Release's score must be than the held file's to replace it inside a Level: one number per Kind, 100 unless set, at least 1 (#2756). Replaced the fixed `REPLACE_MARGIN` of 150. The Tuner shows it under the Points. |
| Prefer HDR | `Level::prefer_hdr`, `Fit::hdr_preferred` | `prefer_hdr` | A Level's option: the `hdr` points and the three HDR rows under them count only at such a Level (4.3), never required. HDR has no exception in replacing: it is points (2.3). Page word: Prefer HDR (`PREFER_HDR_WORD`). |
| HDR base | `Hdr::facts` | `hdr10_plus`, `dolby_vision_alone` (points) | The base of `Hdr::facts`: HDR10, HDR10+ or HLG, alone or under Dolby Vision. It plays right without Dolby Vision. In a Level that prefers HDR, Dolby Vision with none scores `dolby_vision_alone` (4.3). |
| HDR from | `HdrFrom`, `Quality::hdr_from`, `Quality::as_file`, `Parser::parse_file` | `hdr_from` | Where a Release's HDR was read: `name` (stated) or `source` (a 2160p Blu-ray silent on HDR reads HDR10, #2562). Served on a Quality and a Comparison's facts. A file holds no source reading: its name proves only what it states, its headers the rest (8.1). A disc image does, as its headers are never read (#2583). |
| Capture | `rank::capture` | `recorded_from_tv` (points) | A Release whose source is TV (HDTV, PDTV, DSR, SDTV); an unknown source is not one. Scores `recorded_from_tv` (4.3). |
| Upscaled | `Quality::upscaled`, `Facts::upscaled` | `upscaled` (quality, points) | A Release whose name says its picture was upscaled (`UPSCALED`, `AI-Enhanced`); a held file is upscaled when the Release it came from was. Keeps its Level; scores `upscaled` (4.3), as a held file does (2.3). Page word: upscaled. |
| Release id | `ReleaseId`, `ReleaseId::with_site_id` | `release_id` | A Release's stable id, hashed from its Tracker's id, name and Site id. |
| Download | | `download`, `release_name` (`download_list`) | A Release handed to a download client. Pages name it by its Release's name; `name` is the client's. |
| Job | `Job`, `JobId`, `JobSummary`, `Placed` | `job`, `job_id`, `job_part` | One attempt to get Parts through the Stages; or a Move to Job stored before #2685 (Stage `move`), which no code makes now. `JobSummary` is a Job as `job_list` serves it. |
| Task | `Task`, `TaskId`, `TaskChange`, `AddedChange` (`task_add`'s, no bulk kind), `TaskState`, `TaskAdded`, `TaskHandler` (bulk: `MediaPathScanTask`, `TitleRefreshTask`, `TitleSearchTask`), `Engine::add_tasks`, `Engine::queuing`, `Engine::run_tasks`; UI `TaskBar` | `task`, `task_id`, `task_add`, `task_list`, `task_cancel`, `kind`, `last_alive_at`, `queued`, `running`, `done`, `failed`, `canceled`, `run`, `task_counts`, `task_title_counts`, `titles` (`task_list`), `searching`, `plan` and `searches` (`task_add`) | One change to one Title from a queued list: a Profile (`title.set_profile`), Locked on or off (`title.set_locked`), a removal (`title.remove`), one file of a Move to (`file.move`; a move is one Task per file), or a Library Doctor mark on one file (`file.replace`, `file.ignore`). Or bulk work Bowerbird queues (`bulk`): a scan of one Media path (`media_path.scan`), a refresh of one show (`title.refresh`), the one search of a Title after a scan gives it a Want or a Tuner save judges it anew (`title.search`, `Engine::queue_searches`, `Engine::searching_titles`, `Engine::tuned_titles` and its `Tuned`; `settings_save`'s `searches` counts them, with `plan` before); at most one waits per kind and Title or Media path, and they run after the rest. `OWN` is the `by` of a Task no Caller asked for. While Tasks of a Title are planned and queued, the Title is `queuing` and its Jobs start no file work. Its kind, `entity.action`, names its handler (`TaskHandler`), which plans it, runs it and ends it; a run ends it done or failed, and a restart queues a running Task again; a stored Task whose kind has none is ignored. `last_alive_at` is its alive mark, stored once a minute while its handler works. Stored and run one at a time in the order queued, `searches` kinds after the rest, bulk kinds last. A run is the Tasks queued while any was waiting (engine.md). `task_counts` holds a run's counts by state; `task_title_counts` a Title's counts in a run, which `task_list` serves with `titles: true`. A `title.set_profile` ends once no search of its Title runs, `searching` meanwhile, and runs after the kinds that wait on none (`TaskHandler::searches`); `task_add` with `plan` queues nothing and answers each Profile change's `searches`. Not a Job. |
| Offered | `JobRow::fed` | `job.offered`, `job.found_by` | Releases a Job judges instead of searching: a Feed's, or those the Job `found_by` names found. Only a Feed's wait before choosing. |
| From feed | `JobRecord::from_feed`, `JobRow::unsearched` | `job.from_feed` | Releases a Feed brought a Job yet to search or judge, or that it was offered when a person asked for a search. It judges them with what it finds, and forgets them. |
| Fold | `Job::searches` | `searches` | A failed Job that chose nothing replacing the same failed Job before it. |
| Searched at | `WantDetail::searched_at`, `want::set_searched` | `part.searched_at`, `searched_at` | When a Job last asked the Trackers for a Part, or took a Feed's Releases for it. |
| Last attempt | `Attempt`, `AttemptOutcome`, `WantDetail::last_attempt` | `last_attempt`, `outcome`, `shadowed`, `none_fit`, `nothing_found_yet`, `canceled`, `several`, `refused`, `unanswered` | A Want's last search, at its Searched at, worded from its newest Job whose state is not canceled, or while unmatched its Match attempt; with what came of it in one word. A Job holding a Shadow choice reads Shadowed, not Taken. A failed Job reads by its Job outcome; nothing found reads Nothing found yet, as a Want with a last search still looks. `refused` reads Match refused: Refused is a Refusal's word. |
| Job outcome | `JobOutcome`, `Missed::outcome`, `want::ended_outcome` | `outcome`, `nothing_found`, `none_fit`, `canceled`, `failed` | What a failed Job came to, from its newest step: a person's cancel's refuse step is `canceled`; a miss with Trackers answering and nothing listed is `nothing_found`, with Releases seen `none_fit`; no Tracker answering, or any other end, `failed`. Served on `job_list`, `job_get` and a Missed; the stored state stays `failed`. The outcome `canceled` is not the Job state `canceled`, which stopped at a Step boundary. |
| Search at | `WantDetail::search_at`, `want::SearchAtOf`, `Engine::search_starts`, `BacklogSearch::starts` | `search_at` | When the worker's next search for one of a Want's Parts starts, foreseen from the search pacer and the backlog search's queue. Beside `match_at` for an unmatched Want; `want::Due` carries both. |
| Step | | `step` | One plugin invocation within a Stage. |
| Step result | `StepResult`, `StepResultId` | `step_result` | The recorded outcome and reason of one Step. |
| Comparison | `Comparison`, `ComparisonReason`, `Facts`, `Fact`, `HdrSeen`, `Target`, `words::comparison_line`, `words::fact_cell`; `comparisonLine`, `factCell`, `Comparisons` (`ui/src/comparison.tsx`) | `compared`, `reason`, `better`, `decided`, `held`, `release`, `held.target`, `release.target`, `parts`, `bytes_per_hour_up_to`, `incomplete` | A Release held against a file it would replace (#2488): one Reason constant, both sides' facts, the row that decided. Reasons: `held_pre_release`, `held_no_level`, `held_incomplete`, `level_up`, `level_down`, `language_unlisted`, `language_up`, `language_down`, `score_up`, `score_short`, `done`, `file_shared`, `picked`, `locked`. Served on a `judged` step, `release_list`, `release_explain` (`upgrade`) and Compare. Each side carries its own Level's `target` (#2889). Parts sharing a verdict read as one, held sizes as a range. Its one line, `score_up · 0 → 250 · S04E01–E03`, is the step's reason for a Release it refuses. A held file's HDR not read yet (`MediaFile::hdr_unread`) is `unread`. A Level is `Level 1, 2160p`; an incomplete held file's is `Level 2, 1080p, Incomplete`. HDR is `HDR_WORDS`. |
| Step detail | `StepDetail`, `RuledOut`, `DecidedBy`, `JobRefusal` | `detail`, `searched`, `judged`, `chosen`, `collecting`, `missed`, `needs_help`, `ruled_out`, `ruled_out_words`, `decided_by`, `refusals`, `running_assumed`, `largest`, `canceled`, `bytes`, `published_at`, `category_language`, `category`, `ids` | The typed facts of a Search or Decide step result, and of a person's cancel's refuse step (`canceled`, who canceled). A Judged Release's optional `bytes`, `published_at`, `category_language`, `category` and `ids` let `release_rank` rank it again. |
| Missed | `Missed`, `MissCause`, `BestMissed`, `WantDetail::missed` | `missed`, `asked`, `causes`, `best`, `lacked`, `held`, `unsearched`, `unsure`, `lead`, `terms`, `outcome` | What a Decide that took nothing saw, and why, with its Job outcome. `held` marks a `best` a held file came from. |
| Best seen | `BestSeen`, `WantDetail::best_seen`, `want::with_best_seen` | `best_seen`, `why`, `indexers` | With nothing held, the `best` of a film's last Missed, or of each season's with no episode held, with the Trackers that offered it. |

## Kinds

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Film | `Kind::Film` | `film` | A Title that is one Part. |
| Numbering Tag | `Numbering::tag`, `Tag::is_numbering` | `daily`, `anime` | A Tag that sets a show's Numbering: `daily` by air date, `anime` by Absolute number too. Does nothing on a film. |
| Numbering | `Numbering`, `Title::numbering` | | How a show's Parts are searched and matched, from its Tags: air date (`daily`), Absolute number (`anime`), else season and number. |
| Show | `Kind::Show`, `Kind::is_show` | `show` | A Title whose Parts are episodes; its Numbering from its Tags. Never `series`. |
| Episode | | `episode` | Prose for a Part of a show. |

## Want lifecycle

One Want per Title, for the Title's whole life: never deleted, never replaced. It has no state column: Done and Canceled are read (`WantState::of`).

| Step | Meaning |
|---|---|
| Ask | `want_add`, Event `want_added`: the Title's first ask makes its Want. |
| Widen | `want::widen`, `Scope::widened`: asking again for a Title with a Want, or clicking a season on its page, makes its Scope the union of the old and the asked, which reopens it. A Profile named replaces the Title's. A pick widens too; `want_search` answers the episodes it added as `widened`. |
| Matched | `Want::matched`: a Metadata source confirmed the Title and added its Parts. A Title with no id is not matched, whatever is stored (#2870). |
| Needs a match | `Title::needs_pick`: several of the source's Titles fit its name, or a Near match its files contradict, and nothing settles it; an id resolves it. |
| Near match | `Pick::Near`: the only search result agreeing with a Title's name, and only by a stripped suffix, an alias or a year off. |
| Namesakes | `Title::namesakes`, `Namesakes`: where the source placed the Title among those sharing its Kind, name and year. Any but the first gets its id in a folder Bowerbird makes. |
| Same-named | `want::same_named`, `Candidate::same_named`, the Rule `same_named`: the other Titles of a Title's Kind, not removed, that share one of its release names, whatever their year. A Release that fits one of them too is taken for neither, unless a person picks it. |
| Progress | `WantProgress`, `PartActivity`: its Parts in scope by state, counted at read. |
| State | `WantState`: the one word a Want reads as; see Want states. |
| New Want Profile | `UserRecord.new_want_profile_id`, `bowerbird_auth::new_want_profile`: a user's Profile for a new Want, the one their last `new_want_profile_set` named, else `4k-web`. `want_add` never changes it. `Nudge::NewWantProfile` tells open pages it moved. The web UI calls it Default. |
| Fulfilled | `WantProgress::done`, `done_want!`, `want::is_done`, `want::available_done`, `want::refreshed_shows`, `Wanted.done`: the Scope closed and every Part that counts held, whatever its files' quality; a state, not a deletion. A fulfilled Want is `available`, or `off_target` while a held file is off its Level's target (#2142); both read In Library. An unmatched Want is never fulfilled, whatever `done_at` stores (#2885). `fulfill` sets `WantRecord.done_at` and logs Event `want_fulfilled` once each time, and `want_changed` `reopened` when it stops being done. A scan's adopted Want, or one the first start makes, done at once gets `done_at` without `want_fulfilled`: nothing was fetched. |
| Cancel | `want_cancel`, Event `want_canceled`: the Scope becomes empty (`Scope::nothing`) and the Want reads Canceled. Only `want_cancel` empties a Scope: `want_add` and `want_rescope` refuse one that asks for nothing. Asking again widens it back; held Parts rejoin only when named. The Scope it had is kept (`WantRecord::canceled_scope`), and Ask again (`WantDetail::ask_again`) sets it back. |
| Open | `open_want!`, `want::is_open`: neither done (`done_at` on a matched Want) nor canceled (Scope empty); what the bowerbird_wants gauges, retention, still_wanted, the match loop, the backlog search, `want_list`'s default and `open`, and the Wants page's Open tab read. An Off target Want is fulfilled, so not open (#2469). An open Want's files are searched for better; a fulfilled Want's only when off target, after every other (`backlog_wanted`). |

## Matching

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Match | `bowerbird_metadata::find`, `find_for_adopted`, `want::match_adopted`, `want::rematch` | `want_match`, `want_matched`, `title_refresh` | A Metadata source filling in an unmatched Title and adding its Parts, or a person moving a matched Title to another entry. Not the Matcher. |
| Call budget | `CallBudget`, `EngineSettings::adopted_calls` | | How often the worker may ask the source while matching adopted Titles, a Frequency counted past the File cache. |
| Lookup | `MetadataSource::lookup` | `title_lookup` | Fetching one Title with its Parts from the source by id, storing nothing. |
| Slug | `MetadataSource::tvdb_id_by_slug` | | TheTVDB's name for a show in its site links (`thetvdb.com/series/<slug>`), digits only for a show named by a number. It is read into TheTVDB's id by one call. No Title stores it. TheTVDB and Skyhook read it; TMDB reads none. |
| Known | `Known`, `want::KnownTitle` | `known` | A search candidate that is already a Title. |
| Local search | crate `bowerbird-metadata`, module `local` | `title_search` with `local: true` | What Bowerbird already knows by a name, without asking the source. |
| Searched cache | Memory cache `searched_titles` | | The source's search answers, kept for Local search. |
| Folder id | `bowerbird_library::folder_id` | | An id in a folder's name, as `[tmdbid-1]`: names the Title outright. |
| Match attempt | `MatchAttempt`, `MatchAttemptRecord::not_found_in_row`, `NoMatch::refused`, `warning::NO_MATCH_AFTER` | `match_attempt`, `match_attempt_list`, `not_found`, `refused_until`, `ids_tried`, `no_match`, `match_refused` | The last failed try to match a Title, with the candidates to match it to. `match_refused` marks a try whose match the store refused: another Want holds that Title, or it is kept apart. A Title with ids is looked up by each alone before a try is No match; `ids_tried` names them. A Want's third No match in a row raises its `no_match` Warning (word No match), which its match closes. |
| Refresh | `want::refresh_title`, `Event::ShowsRefreshed`, `RefreshFailure` | `title_refresh`, `refreshing`, `shows_refreshed` | Asking the source again for a matched Title: new Parts, changed dates, a new name, the Classifier's Tags and the poster; for every filled Title also by age (`AgedRefresh`), from five months old, and every one once at a Run now of `title_refresh`. A refresh of every show a call asks for is a `title.refresh` Task per show; `shows_refreshed` is only in older logs. |
| Merge | `want::merge_holders`, `want::match_adopted`, `want::settle_moved` | `merged` (a `title_changed`) | A match or Refresh moving the Parts and files of another Title with one of its ids onto its Title, and dropping the other's row. An adopted Title whose match names another Title merges into that one. When a Refresh could lose something by merging, the id stays with the other, and the refreshed Title gets a `not_merged` Warning naming both. An adopted Title kept apart stays unmatched and gets the same Warning. A moved Part takes the Want's Scope. |

## Want states

Rust `WantState` (`WantState::of`, from `WantFacts` and `WantProgress`), field `state` of a Want, `TitleSummary::want_state` and `Known::want_state`. Those two are none for a held Title whose Want is canceled: `title_list`, `title_get` and the Title search read what it holds (`WantState::of_title`, #1903). The first that holds, in this order. Canceled is tried first but listed and sorted last; `want_list` sorts by this order (`WantState::rank`); a show reads as its most urgent Part. `want_list` leaves out `available`, `off_target` and Canceled unless its `states` names them. The page words `available` and `off_target` both In Library, under one tab (`TAB_OF`, #2791); Done names no Want state. `want_list`, `want_get`, `want_add`, `title_list`, `title_get`, the Title search and a Warning's `title_want` read No Tracker, Read-only and No place; Events keep the stored word ([why](wants.md#no-tracker-read-only-no-place-and-file-quality-are-served-never-logged)). A running Job shows its Stage's word (`decide` reads Choosing, `place` Processing). Parts that do not count toward done (`counts_toward_done`) are left out.

| State | snake_case | When |
|---|---|---|
| Needs a match | `needs_pick` | See Needs a match under Domain. |
| Not matched | `not_matched` | No Metadata source has confirmed it yet. |
| Needs help | `needs_help` | A Part is `needs_help`, or is `skipped` in the Scope with its file gone and named by an open `file_gone` (`PartActivity::gone`). |
| Error | `error` | A downloading Part's Download, or a held file's upgrade's, is stopped by the client on its own error. Only its own Want reads it. Read before Client down ([why](wants.md#a-download-in-error-reads-error-before-client-down)). |
| Client down | `client_down` | A Part, or a held file's upgrade, is queued or downloading while the `client_unavailable` Warning is open in any Client state but `error`. |
| No Tracker | `no_tracker` | It has something to search and no Tracker is used for it: none is set, every one is off, or no Used for takes it. |
| Read-only | `read_only` | It has something to search and its Media path is read-only. |
| No place | `no_place` | It has something to search and no Media path takes it. |
| Stalled | `stalled` | A downloading Part's Download, or a held file's upgrade's, is Stuck, stalled. |
| Not started | `not_started` | A downloading Part's Download, or a held file's upgrade's, is Stuck, not started. |
| Paused | `paused` | A downloading Part's Download, or a held file's upgrade's, is paused in the client. |
| Downloading | `downloading` | A Part, or a held file's upgrade, is downloading. |
| Shadowed | `shadowed` | A Part's running Job holds a Shadow choice. `PartCounts::parts_shadowed` counts only searching or missing ones, which are then not counted missing. |
| Queued | `queued` | No Part downloading, and one whose Release, or upgrade, is taken but not yet downloading. |
| Processing | `processing` | A Part, or a held file's upgrade, is processing. |
| Choosing | `choosing` | A Job is choosing for a Part. |
| Searching | `searching` | A Part is searching. Not a Tracker's `searching` section, which holds how it is searched. |
| Stopped | `stopped` | A missing Part is Stopped (`WantProgress::stopped`). |
| Missing | `missing` | A Part is missing. |
| Not out yet | `unreleased` | Everything out is held, and a Part is not out yet or the show lists no episode yet. |
| May return | `may_return` | Everything is held, and the Scope is not closed. |
| In Library | `off_target` | Fulfilled, and a held file that counts is off its Level's target (`WantProgress::off_target`, `Judged::OffTarget`): not done, still searched for. Called Off target where the two must be told apart. |
| In Library | `available` | Fulfilled, and no held file is off target: on target, or in range at a Level with no target. A running upgrade shows its word above, and the Want stays done (`WantState::done`). |
| Canceled | `canceled` | The Scope is empty. |

**Closed** (`Scope::closed`, `want::season_closed`): nothing more can come into a Scope. A season is Closed once the show has ended, or, for a season not 0, once a later season is listed.

**Stopped** (`PartRecord::stopped`, `want::set_stopped`, `want::forget_stops`, `DatedPart::stopped`): a Part whose Download a person canceled with Cancel and remove. No backlog search, Feed or upgrade takes a Release for it (`SEARCHED`, `kept_as_is!`) until a person picks one or searches the Want (`want_search`). A held one reads what it holds. Not Stopping, a Download about to leave the client.

**Asked** (`PartRecord::asked`, `want::asked`, `want::rematch`): a Part an ask moved to `missing`, or a missing Part whose Title's match changed, that no search Job has started for since. The worker searches it at once. Not `Missed::asked`, a count of Trackers.

**Dropped** (`PartRecord::dropped`): a numbered Part the source no longer lists. It counts toward done only with a file, and no search takes it (the backlog search, the Feed, a manual search).

"Something to search" is a Part choosing, searching or missing, or, while the Want is not fulfilled, a held file its Profile wants better, or a held file off target.

**Good enough** (`Judged`, `want::JudgedOf`): a held file at the Profile's top Level, on its target where it has one, else in range, and not in a later language on `engine.languages`. Otherwise it wants better: below the top Level, off target, in a later language, a cam, or meeting no Level. Counted (`wants_better` by `Looking`: a fulfilled Want also counts a file stating a second language while `engine.upgrade_language_when_done` is on), never what keeps a Want open. A fulfilled Want's file off target is `Judged::OffTarget`, which keeps it from done.

**Wants better reason** (`WantsBetterReason`, `WantProgress::wants_better_reason`, `Judged::reason`): why a held file is not good enough, one constant: `below_top_level` (a cam or a file meeting no Level too), `off_target`, `language_standing`. A Want shows the first among its files in that order, beside its Profile on the Wants page. None means it looks for nothing better. The Library's Wants better (`want::wanting_better_titles`) lists exactly the Titles whose Want has one: both read its `WantProgress`.

## Part states

Rust `PartState`, column `state`.

| State | Meaning |
|---|---|
| `unreleased` | Not out yet. |
| `missing` | Out, wanted, no file. One whose running Job holds its Download is served `downloading` (`PartActivity::new`). |
| `searching` | Asking the Trackers. |
| `downloading` | Release grabbed, in the download client. |
| `processing` | Unpack, verify, match, place. |
| `available` | In the Library. |
| `needs_help` | A cause a person fixes: a Processor error, a Download's file Bowerbird cannot read, naming or the Placer failed, or the Guard would not place. Not searched until `refusal_clear`. Refused Releases never send a Part here. |
| `skipped` | Outside the Want's Scope, or its file is gone. The Library reads one holding a live file as `available` (`want::held_state`). |

**Out** (`part::is_out`, `part::out_day`, `ReleaseDates::out_day`, `ReleaseDates::film_year`, `out_date`, `out_dates` (`title_lookup`), `WantDetail::released`, `want::with_released`, the `released` sort): a Part is out once Releases can exist: its earliest cinema, digital or physical date, or the day after its air date (UTC); a film with no date at all, from 1 January after its year (6.1); with no year either, never. An episode with no date is out with the first later episode of its season (6.10). A stored Part in any state but `unreleased` and `skipped` is out whatever its dates. A Want's `released` is the soonest out day of its Parts in Scope, past or future; its `out_date` only of those not out yet. A Title is out once every Part is out and, for a show, its status is ended (`pacing::refresh_rest`). From then on only its age refreshes it.

## Job states

Rust `JobState`, column `state`.

| State | Meaning |
|---|---|
| `running` | Not done; the worker picks it up, also after a restart. |
| `succeeded` | Every Part it holds that is still wanted is in the Library. |
| `failed` | Ended without some of its Parts; the last step result says why, its Job outcome what it came to. A search that took nothing ends here too, so the state alone never reads Failed on a page. |
| `canceled` | Stopped at a Step boundary: no Part it holds is wanted any more, or a season pack another Job chose took them all (its `step aside` step). |

**Job words** (`jobWord`): the one word a page shows for a Job.

| Job | Word |
|---|---|
| `running` | Its Stage's Want state: Searching, Choosing, Processing, or Moving in Move; in Fetch its Download's word (Download words), Shadowed while it holds a Shadow choice |
| `succeeded` | In Library; Moved in Move |
| `failed`, `needs_help` | Needs help |
| `failed`, outcome `canceled` | Canceled, then who canceled |
| `failed`, outcome `nothing_found` | Nothing found |
| `failed`, outcome `none_fit` | None fits |
| `failed`, otherwise | Failed |
| `canceled`, its Parts taken by another Job (`taken_over`) | Taken over, then who picked when a pick took them |
| `canceled` | Canceled |

A Release a Job gave up on reads Refused on every page, never "given up" or "failed".

**Download words** (`downloadWord`, `DOWNLOAD_WORDS`): the one word every page shows for a running Download, the first that holds. A Want's Parts count as Queued, Error, Not started, Stalled, Paused or Downloading (`WantProgress`), and the Want reads the same word, so a count never says another word than the state beside it. The client's own word (`message`) is never one; it sits behind the Download's question mark unless a Stuck Download's `stuck.reason` takes its place.

| Download | Word |
|---|---|
| `stopping` | Stopping |
| `queued` | Queued |
| `stuck`, `not_started` | Not started |
| `stuck`, `stalled` | Stalled |
| `downloading` | Downloading |
| `paused` | Paused |
| `error` | Error |
| `completed` | Downloaded, or Seeding while it seeds for its Job |

A Stuck Download's word reads with its span: "Stalled for 3 d". A stale figure's age reads "reported 26 s ago".

**Miss reasons** (`RuledOut::words`, `RuledOut::short`, `Unmet::short`, `Missed::lead`): why a search took nothing, the same words on every page and in `want_get`. A count leads each group: "12 outside the Profile, 4 in other languages". The pill in Pick Release and Best seen, and Compare's Turned down count, is the short form. A Tracker reads by its name (`missedLead`, `MissedWords`). The closest Release follows: "closest: WEB-DL 2160p, no Level for 2160p". No reason line ends on " · " (`dotJoined`).

| Reason | After a count | Pill |
|---|---|---|
| `parts` | for other episodes | Other episodes |
| `left_out` | season packs hold episodes left out ("1 season pack holds …") | Left out |
| `refused` | already refused | Refused |
| `no_level` | outside the Profile | Outside the Profile; a size miss: Too big for its Level, Too small for its Level |
| `not_upgrade` | no better than the file held | Not better |
| `one_missing` | season packs, 1 episode missing | 1 episode missing |
| `unsure` | with unclear episode numbers | Unsure |
| `rules`, `title_match` | for another Title | Other Title |
| `rules`, `languages` | in other languages | Other language |

A last search's word (`AttemptOutcome`): Taken, Shadowed (a Shadow choice waits at Fetch), None fits (a search that took nothing), Failed. A last match's: No match (the metadata source answered and nothing fits), Several matches, No answer. No match is never Not found, a media file a scan could not find. In Change match, the Title's own entry reads Current match (`CURRENT_MATCH_LABEL`). A film entry listed more than a tenth off the held file's running time reads Shorter or Longer (`LENGTH_LABEL`).

## Stages

Rust `Stage`, column `stage`. Search to Place are fixed, in this order; Move stands outside that order.

| Stage | snake_case | Meaning |
|---|---|---|
| Search | `search` | Ask Trackers for Releases. |
| Decide | `decide` | Parse Releases, run the Rule chain, rank and choose. |
| Fetch | `fetch` | Hand the chosen Release to the download client. |
| Process | `process` | Run the Processor, if one applies, over the finished Download. |
| Place | `place` | Match files to Parts, verify them, and put them in the Library. |
| Move | `move` | The Stage of a Move to Job stored before #2685; no code makes one now, a move is Tasks. |

## Engine

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Engine | `Engine`, `EngineSettings`, `TrackerSettings` | `engine` | Walks Jobs through the Stages; its worker runs inside `serve`. Crate `bowerbird-engine`. |
| Worker round | `Engine::round_at`, `Engine::pace`, `pacing` (`Pacer`, `Backoff`) | `bowerbird_worker_rounds_total` | One pass of the worker's Jobs loop, every 30 s or when an operation wakes it. Its timing is "pace", never "schedule". |
| File work | `FileWork` | | One Job's Process and Place, run apart from the Worker round; one Job's at a time. A cancel read after it placed files ends the Job `succeeded`. |
| Plugins | `Plugins` | | The plugins Jobs run over, chosen once in `main.rs`. |
| Mode: Active, Shadow | `bowerbird_core::Mode`, `Mode::is_shadow`, `ServeSettings::mode` | `serve.mode`, `active`, `shadow`, `mode` (`system_info`) | The run mode, which is not `CollectMode`. Active downloads what it chooses. Shadow chooses and records, and fetches and adds nothing. Read once at start (invariant 7). |
| Indexers | `Indexers` | | One Indexer per Tracker in Config, asked at every Search. |
| Stuck: not started, stalled | `Stuck`, `StuckKind`, `stall::Limits`, `DownloadClient::why_stuck` | `stuck`, `not_started`, `stalled`, `since`, `reason` | A running Download with no byte yet, or no new one since some. Only time the client says `downloading` counts. Pages show it with how long. `reason` is the client's why, such as its Tracker's error. |
| Replace a stuck Download | `DownloadSettings::replace_not_started_after`, `replace_stalled_after` | `downloads.replace_not_started_after`, `downloads.replace_stalled_after` | Past its limit, a stuck Download is removed and its Release refused only once another fitting Release is found, which starts at once. |
| Alternatives | `JobRecord::alternatives`, `Alternatives`, `JudgedAlternatives` | `alternatives` | Other fitting Releases a Job knows once it has chosen (`JobRow::chosen`: Fetch, Process or Place), from its Decide, later Feeds, and Jobs it took Parts from, ranked and cut to `job::ALTERNATIVES_KEPT` by Decide and by `job::offer`, while a take appends unranked; looked at first when its Download is stuck, and judged every round while it waits on a Shadow choice. `Alternatives::Drop` removes the judged ones. A Job that places keeps them until they are judged as a Feed's Releases against its file (`job::left_alternatives`). |
| Seeding | `job::Seeding` (`job::Hold::Own`) | `job.seeding_since`, `job.placed` | A Download whose files are placed, kept to seed until its Tracker's Seeding rule removes it. |
| Seeding rule | `SeedingRule`, `Tracker::seeding_rule` | `seeding` | A Tracker's Unmanaged or Managed, with its conditions. Only the Tracker states one; none is Unmanaged. |
| Unmanaged | `SeedingRule::UNMANAGED` | `managed: false` | Bowerbird never removes a complete download of this Tracker, placed or let go of; the client's own limits apply. |
| Managed | `SeedingRule::managed`, `RemoveWhen` (`remove_when`) | `managed: true`, `ratio`, `seed_time`, `remove_when` (`any`, `all`) | Bowerbird removes a complete download once its conditions are met: at the first one met, or once all are. At least one is checked. |
| Seed time | `SeedingRule::seed_time` | `seed_time` | How long a Download seeds before Managed removes it, counted from placing or from when its Job let go of it. A Span (`5d12h`). `0s` removes it at once. |
| Put off | `JobRecord::put_off`, `Transition::put_off`, `job::OtherTitleHolds`, `DownloadHolder::placed_as` | `job.put_off` | A Release whose Download another Title's Job runs with. Its Job waits at Fetch and asks no Tracker. The wait is stored, so a restart asks none either (#1687). The wait ends when that Job lets go: refused if that Job succeeded with the Download, or ended with files placed from it (`job.placed`; `other_title`), even after the client no longer has it; taken otherwise. Past the stall limits the waiting Job replaces it as a stuck Download (#1679). |
| Judged under | `JobRecord::judged_under`, `JobRecord::judged_levels`, `job::keep_judged_under`, `Engine::ruled_out_by_edit`, `SaveNote::ruled_out` | `job.judged_under`, `job.judged_levels`, `ruled_out` (`settings_save`'s written Profile) | The Profile, and its Levels, a running Download's Release was last judged to fit; cleared when the Release changes. A start judges the Download again only under another Profile or edited Levels (#1998, #2777). A save that edits a Profile's Levels says how many running Downloads the edit rules out. |
| Seeding out | `SeedingOut`, `job::Seeding` (`job::Hold::SeedingOut`) | `job.seeding_out`, `refusal_list.seeding`, `download_list` `needs_help` | A complete Download refused, canceled, or left by a Job that needs help or failed, with nothing placed from it, kept in the client as its Tracker's rule says. The Job lets go of it (`Engine::let_go`, `Engine::seed_out_ended`), as it lets go of a Part it gives back. One whose Job's question is open waits for the answer (`job::Seeding::needs_help`). Also: one whose removal the client did not answer (`SeedingOut::removal_unanswered`), complete or not, is removed at the first round the client answers, whatever the rule or an open question. It holds the Download as a running or placed Job does (`job::Hold`: `Own` for running, succeeded or placed, `SeedingOut` for one entry; `job::download_holders`; a hold counts here while `DownloadHolder::in_client`: running, seeding, or seeding out): the last hold to let go removes it. |
| Step outcome | `StepOutcome` | `outcome` | `ok`, `accepted`, `rejected` or `failed`. |
| Refusal | `Refusal`, `RefusalId` | `refusal`, `refusal_id`, `refusal_list`, `refusal_clear`, `refusal_cleared`, `keep`, `refusals` (`WantDetail`: one per Release name, of its missing Parts), `forgotten` (`JobRefusal`: no Refusal of its Job names the Release now) | A Release refused for a Part, with the reason; Decide never takes it for that Part again. There is no limit on how many. Not a Rule's reject. |
| Refusal cause | `RefusalCause` | `cause` | Why a Release was refused, in one word: `not_added`, `failed`, `not_started`, `stalled`, `vanished`, `short`, `processor`, `verify`, `no_video`, `wrong_video`, `wrong_language`, `other_length`, `no_audio`, `unchecked`, `wrong_torrent`, `other_title`, `canceled`, `unsure`, `ruled_out`. A Refusal with cause `unsure` carries `Refusal::unsure`, and a pick may take it. |
| Needs help cause | `want::NeedsHelp`, `want::HelpCause` | `needs_help` (`want_get`), `from` (`job`, `file_gone`) | Why Parts read Needs help now: for a `needs_help` Part, the reason of its newest Job when that Job left it so; for a gone one, its open `file_gone`. Not a Refusal. |
| Blocked | `Refusal::blocked_by`, `Refused::blocked`, `pick::blocked` | `blocked_by`, `Blocked` (`release_list`'s `ruled_out`) | A Refusal with `cause` `canceled` and a `blocked_by`: a person canceled its Download, or picked another over it. Decide never takes it again, but a pick may. |
| Cancel a download | `JobRecord::cancel`, `job::DownloadCancel` (the stored ask), `DownloadCancelOp`, `job::ask_cancel`, `Engine::cancel_download` | `download_cancel`, `cancel` | A person asks to stop a running Job's Download. The worker removes it with its files, blocks its Release and ends the Job; its Parts are Stopped. The confirm's two choices, Cancel and remove and Select different Release, both ask it; the second then opens Pick Release. Not `want_cancel`: the Want stays open. |
| Best Release | `RELEASE_CHOICE_LABEL.best`, `want::PickAnswer::BestRelease`, UI `addedWith` | `picked: false` (`want_add`) | The add dialog's default answer to Release: Decide chooses. Add falls back to it when nothing is out or nothing listed can be picked. |
| Pick Release | `pick.rs`, `Engine::pick`, `PartRecord::picked`, `Job::picked` (stored `JobRecord::picked`), `ReleaseListOutput` | `release_list`, `release_name` (`want_add`, `want_search`), `picked` (`WantDetail`), `job.picked`, `held` (`ListedRelease`), `reason` (`ListedRelease`) | A person takes one Release from `release_list`, overruling the Profile and the Rules but `title_match`. Its Job starts at Fetch, taking its Parts from a Job that has not chosen (`job::take_from`). A Download that holds all a list asks for is replaced: its Job goes on with the pick (`job::ask_pick_over`), or hands the pick its Parts and keeps the rest (`job::give_to_pick`). `release_list`'s `running_release` names it. A Shadow choice that holds them is replaced too, with nothing removed and nothing asked first (`job::shadow_choices`); its row reads Shadowed. Its file is never bettered, and a failed pick reads needs help, until Search now, another pick or a Profile change; a pick still downloading keeps its mark through Search now and a Profile change (`job::forget_picks`). From a Title's page it replaces a held file and asks the Title's one Want (`want::ask_pick`). `held` marks the Release a held file came from (`MediaFile::release_name`). |
| Pick lists | Memory cache `pick::PickLists`, `KEPT_FOR` | | `release_list`'s answers, kept half an hour for a pick to take with no second search. |
| Tuner search | `TunerSearch`, `TunerSearching`, `SearchFailed`, `Engine::start_tuner_search`, `Engine::tuner_search`, `Engine::tuner_answers`, `TUNER_SEARCH_KEPT_FOR`, table `tuner_search`, Nudge `TunerSearch` | `release_rank`'s `search`, `searching` and `search_failed`; Nudge `tuner_search` | A search a Tuner card asks for, as `release_list` searches: no Job, nothing taken. Runs only when the Title has no search, a Job's or the Tuner's, younger than 12 hours; one at a time per Title. A background search, so it outlives the ask; not a Task, since it keeps nothing across a restart and a card must change nothing; it ends with a `tuner_search` Nudge. Its answers are stored, the newest per Title, for `release_rank` to rank; a failure is held in memory until the next search. |

## Placement

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Placement | `Placement` | `placement` | One file put at a destination, atomically, by the first Placement method that works. Not a Placement rule. |
| Placement method | `PlacementMethod` | `method` | How a file got there: `block_share`, `reflink`, `hardlink`, `copy`, or `move` (only of a file in an Unpack folder). |
| Storage, filesystem preset | `Storage`, `FilesystemPreset` | `storage`, `filesystem` | The Placement methods tried on a path, in order; a preset (`zfs`, `btrfs`, `xfs`, `plain`) names an order. Not the Store. |
| Probe | `StorageProbe`, `Placer::probe`, `MediaPathProbe` | `media_path_storage`, `read_only` | Placing a small file once by each method in a Media path, to learn what works there and whether it is read-only. Never run in Shadow. |
| Folder check | `Engine::check_folder`, `FolderCheck`; UI `FOLDER_STATE_LABEL` | `media_path_check`, `folder`, `overlaps` | A Probe of a typed folder before it is a Media path, recorded nowhere: onboarding's Media paths step and the Add Media path dialog read it. A folder that would overlap a Media path or an Own folder answers `overlaps` and is not probed; the Media path being moved (`media_path_id`) does not count. In Shadow it only looks for the folder. |
| Guard | `bowerbird_library::guard`, `Guard`, `Clearance`, `Overwrite` | `guard` | The one way a file under a Media path is deleted or placed. [file-safety.md](file-safety.md). |
| Own folders, overlap | `OwnFolders`, `Overlap` | `overlap` | Bowerbird's own folders, which no Media path may hold or lie in. |
| Save path overlap | `save_path_overlaps`, `WarningKind::SavePathOverlap`, `QbittorrentSettings::local_save_path` | `save_path_overlap` | A Media path that holds the download client's save path (`qbittorrent.save_path` through `path_mappings`) or lies inside it, by the Own folders' rule. `settings_save` refuses one it would make; one already there raises a Warning per Media path, word Overlap. |
| Placing file | `DestinationPath::placing_path`, `is_placing_name`, `bowerbird_engine` module `placing` | `placing` | The hidden `.<name>.bowerbird-<job id>` a placement writes before naming the destination; a film's piece under an old piece's name waits under it until every piece is placed. |
| In flight | table `in_flight`, `in_flight::record`, `in_flight::forget` | | A Job's or a move Task's destinations from before anything is placed there until its next transition commits; a scan leaves them alone, after a restart too. Column `job_id` holds that owner's id. |
| Fallback | `Fallback` | `fell_back` | A Placement method skipped because the filesystem could not do it, or could not share. |
| Placed | `Placed` | | What a Placement reports: method, bytes, Fallbacks. |
| Source path, destination path | `SourcePath`, `DestinationPath` | `source`, `destination` | A Placement's two files. Not the video Source. |

## Library

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Naming | `naming::placed_path` | `naming` (module) | Where a placed file goes under its Media path: `Title (Year)/Title (Year) [Quality][HDR]`, an episode `Title (Year)/Season 01/Title - S01E05 [Quality][HDR]`; the HDR bracket is dropped when the file has no HDR stated or measured. |
| Library path | `LibraryPath` | `path` | A path in the Library, relative to its Media path. |
| Live, replaced (retire) | `media_file::live`, `media_file::retiring`, `media_file::replace`, `media_file::replace_in_place`, `ReplacedFile` | `replaced_by`, `replaced`, `replaced_files` | A media file is live until an upgrade replaces it or a scan marks it gone. A replaced row stays until a file of the same Part is recorded at its path, and the upgrading Job keeps each replaced file as it was. A path only replaced rows hold is not known: a file found there is new. A file of another size at a recorded path is replaced in place: its row takes a new id, and `library_scanned` keeps the old file as it was. |
| Gone | `media_file::mark_gone` | `gone`, `gone_at`, `confirm_gone`, `max_gone`, `refused` | A media file a scan found missing from disk and found nowhere else. `max_gone` does not count one whose every Part got a new file in the same scan. |
| Not found (media file) | `MediaFile::not_found`, `media_file::set_not_found` | `not_found` | A media file a refused scan found missing from its path, until a scan finds it moved or marks it gone; counted beside its Title. Not the metadata source's `not_found`, which reads No match (`NO_MATCH_LABEL`), nor the Not found page an unknown id reads (the operation error kind `not_found`); the same sense as Removed's `files_not_found`. |
| Moved (media file) | `media_file::follow` | `moved` | A media file a scan found at another path, by its size and header: its record moves with it. |
| Adopt | `Adopted`, `media_file::adopt_kept`, `want::AdoptKeptOf` | `adopted`, `library_adopt`, `library_adopted` | Recording a file already in a Media path as a media file. |
| Adopted by hand | `MediaFile::by_hand`, `media_file::record_by_hand` | `by_hand` | A media file a person said the film or episode of with `library_adopt`. An Import does not move it. |
| Ignored | `Ignored` | `library_ignore`, `library_ignored`, `library_unignored`, `undo`, `ignored` | A path a person said is not media; no scan lists it again. Restore takes it back. |
| Library scan | `LibraryScan`, `MediaPathScan`, `LibraryScanStarted`, `Scanning`, `Nudge::Scan` | `library_scan`, `library_scanned`, `moved`, `scanning` (`media_path_list`), `scan` (Nudge) | Walking the Media paths: follow what moved, adopt what is new, mark what is gone. Each Media path's scan is a `media_path.scan` Task (see Task), whether `library_scan`, its Schedule or an added Media path queued it; `scanning` says whether one is in a Media path now. |
| Clues | `Clues`, `recognize` | | What a film file says about itself beyond its name: container tags or an `.nfo`. |
| Season folder | | `season_folder` | A show folder's subfolder holding one season. |
| Files' name | `FilesName`, `files_name`, `find_adopted` | | The name and year a Title's video file names give, tried when its own name finds nothing or only a Near match. |
| File numbering | `FileNumbering` | | Which Part of a show a file names: a Part number, an Air date or an Absolute number. |
| Scan refusal | `ScanRefusal`, `ScanRefusalCause`, `GoneCounts` | `refused`, `scan_refused`, `too_many_gone`, `empty`, `missing`, `unreadable`, `overlap`, `failed` | Why a scan changed nothing in a Media path but not-found marks; `too_many_gone` and `empty` carry the gone counts. Not a Refusal. |
| Unmatchable | `Unmatchable`, `Unmatched`, `MediaPathUnmatched` | `unmatched`, `reason`, `library_unmatched`, `under`, `waiting` | Why a scan left a file alone. |
| Unscanned | `Unmatchable::Unscanned` | `unscanned` | An Unmatchable reason: a film or episode the last scan passed because it was ignored, with no reason from a scan before; the next scan takes it in or lists it. Not Not scanned, a Media path no scan has walked. |
| Unmatched tab | `UnmatchedTab`, `useUnmatched` | `/?unmatched` | The Library's last tab: Titles taken in from disk that need a match or have no match, and files no Title holds; shown only when it has something, a removed Title's kept file or an ignored path included. Not the Unmatchable reason. |
| Complete, Incomplete (Title) | `PartCounts::complete`, `TitleFilter::complete` | `complete` | A Title holding every Part its card counts (`parts_out_all`): every episode out, wanted or not, a special once wanted and out, or held, a film once out. Incomplete holds fewer. A Library filter, never stored. Not Incomplete, a too-short file (`file_incomplete`). |

## Plugin points

| Term | Rust trait | snake_case | Meaning |
|---|---|---|---|
| Metadata source | `MetadataSource`, `MetadataSourceName`, `Sources`, `Routing`, `Watched`, `FilmSource`, `ShowSource`, `MetadataSettings`, `MetadataClient`, `SourceKey`, `METADATA_SOURCE_LABEL`, `sourceWords` | `metadata_source`, `metadata.films`, `metadata.shows`, `films_source`, `shows_source` (`system_info`) | Where a Title's Parts and dates come from: films from `metadata.films` (`relay` by default, `tmdb` or `radarr_metadata`), shows from `metadata.shows` (`relay` by default, `tmdb` or `skyhook`). Under `skyhook`, `tvdb.api_key` picks TheTVDB over Skyhook. `system_info` names the source each kind is asked now. Each has one name (`METADATA_SOURCE_LABEL`, `MetadataSourceName::label`). One that serves another's data reads with it: Skyhook (TheTVDB), Relay (TMDB) for films, Relay (TheTVDB) for shows. [metadata.md](metadata.md). |
| TMDB | `Tmdb`, `TmdbSettings` | `tmdb` | The Movie Database, for films and shows; needs `tmdb.api_key`. Crate `bowerbird-tmdb`. |
| Skyhook | `Skyhook`, `SkyhookSettings` | `skyhook` | Sonarr's keyless service over TheTVDB's data, for shows. Pages name it Skyhook (TheTVDB), never TheTVDB alone. Crate `bowerbird-skyhook`. `SkyhookSettings` holds constants, not a Settings section. |
| TheTVDB | `Tvdb`, `TvdbSettings` | `tvdb`, `tvdb.api_key`, `tvdb.pin` | TheTVDB's own API, read with the user's key (and PIN, for a subscriber key), for shows. Crate `bowerbird-tvdb`, which also holds TheTVDB's words for countries and genres (`codes`). |
| Episode order | `EpisodeOrder`, `EpisodeOrderName`, `OrderedEpisode` | `orders`, `dvd`, `absolute`, `alternate`, `regional`, `alternate_dvd`, `alternate_two` | One of a show's other numberings on TheTVDB besides the aired one, which numbers its Parts: each episode's season and number, by Episode id. Kept on the Title's row, not on `Title`; `title_get` serves them. |
| Episode id | `Part::tvdb_id`, `PartMetadata::tvdb_id` | `tvdb_id` (on a Part) | TheTVDB's id of one episode, from TheTVDB or Skyhook: what joins a Part to its place in each Episode order. |
| Reading | `reading::Reading`, `reading::Orders`, `reading::Read`, `reading::Named`, `reading::Evidence`, `reading::PackReading`, `reading::PackRead` | | One Episode order's episode for a Release name's season and number: a Part, or an orphan, an episode no Part is. The aired reading stands unless evidence (publish time, Fresh, an episode name in the Release) rules it out. Lone: the aired order lacks the number and one Part is every other reading. A season pack's readings come from its file list. [choosing.md](choosing.md#readings-settled-in-1733). |
| File list | `torrent_files`, `Engine::file_list`, `file_numbers`, `JobRecord::listed` | `file list` (a step) | A Download's Download files (`DownloadFile`), from its torrent file at Fetch or from the client once a magnet's Download completes. A torrent file's is not read again at completion. A season pack's file list decides its reading. [choosing.md](choosing.md#a-packs-file-list-settled-in-1734). |
| Unsure | `RuledOut::Unsure`, `Read::Unsure`, `PackRead::Unsure`, `RefusalCause::Unsure`, `Refusal::unsure`, `Missed::unsure`, `want::unsure` | `unsure` | A Release whose readings differ and nothing settles: nothing is taken, and a pick from one episode's list settles it. A season pack is Unsure by its file list at Fetch, or as a magnet let through under another order's season before it is added, kept as a Refusal a pick may overrule. Not a Warning. A missing Part whose last search found only Unsure Releases reads Unsure beside Missing. |
| Radarr's metadata service | `RadarrMetadata`, `RadarrMetadataSettings` | `radarr_metadata` | Radarr's keyless public service, for films; not a person's own Radarr. Crate `bowerbird-radarr-metadata`. `RadarrMetadataSettings` holds constants, not a Settings section. |
| Relay | `Relay`, `bowerbird_relay::Handler` (the server), `RelaySettings`, `PROJECT_RELAY`, `Through`, `RelayAbout`, `RateLimitKey::Relay`, `RelayRefusal` | `relay`, `relay.address`, `relay_about` | A project-run cache passing TMDB's and TheTVDB's answers through unchanged, the binary of crate `bowerbird-relay`: films from TMDB, shows from TheTVDB, with no key of the instance. It also serves its own format (see Relay format). One address, the project's relay (`PROJECT_RELAY`) by default; an own relay's works the same. `relay_about` serves the credit it asks for, read from its `/about` (see Relay config). A relay refusal is the relay turning a call down itself, with the whole body `{"error": reason}`. It reads `forbidden` and the own key is asked; a 404 `not_found` at an own path reads not found. Not a Refusal. |
| Relay format | `relay::encode`, `relay::decode`, `relay::encode_search`, `relay::decode_search`, `relay::OWN_FILM_PATHS`, `relay::OWN_SHOW_PATHS`, `relay::spelled`, `RelayFormat`, `RelayAddress::serves_format`, `Through::source` | `/search/film`, `/film/tmdb/`, `/show/tvdb/` | The relay's own answer, one gzip JSON per search, film or show, whichever upstream it came from (bowerbird-relay#16). A search is asked and kept in one spelling (`relay::spelled`). `RelayFormat` asks those paths at an address whose `/about` lists all of a Kind's. |
| Relay config | `RelayConfig`, `bowerbird_relay::config::Startup`, `StartupError`, `RelayAddress`, `ServedUpstream`, `PathRule`, `Pace`, `RELAY_RATE_LIMIT` | `/about`, `pace`, `paths`, `min_version`, `keep_secs` | The document a relay serves at `/about`: one `ServedUpstream` per source with its credit and paths, the pace a client keeps, the paths and query names it serves, the lowest Bowerbird it serves, and how long the document holds. Kept in the `relay` File cache; a relay that serves none of it gets the built-in pace and every path. Not a Config. `Startup` is the relay's own TOML file read at start, not served. |
| Too old | `WarningKind::RelayTooOld`, `RelayAddress::too_old` | `relay_too_old`, `client_too_old` | A relay refusing this Bowerbird: its 426 `client_too_old`, or a served `min_version` above it. The relay is then not asked until a new `min_version` or the daily check, and one Warning says to update or set the own keys. Its close word is "closed": it closes on a relay's answer, a changed `min_version`, the daily check or routing away from the relay. |
| Edge copy | | `cache.enabled` (`deploy/relay/wrangler.jsonc`) | A relay answer Workers Cache keeps in front of the hosted relay, for as long as the relay's `Cache-Control` says, one per path, query and `User-Agent`. A repeat is answered from it before the Worker runs. [relay.md](relay.md). |
| Edge page | `RelayAddress::behind_an_edge`, `RelayAddress::answered_as_an_edge` | | A relayed 403 or 5xx whose body is neither a relay refusal nor JSON: an HTML page or no body, from something in front of the relay. Its address is not asked for a day; it raises no Warning of its own. |
| Relay call | `RelayCall`, `RelayAddress::busy` | `search_budget` | A search (a path under `/search`) or a lookup, which a relay budgets apart. Its 503 with Retry-After pauses only that kind at the address, at most 5 minutes. |
| Relay build | `about::BUILD` | `build` (`/about`), `BOWERBIRD_RELAY_BUILD`, `release.sh id` | A hash of everything the relay and its Worker are made of: the crates it links, the workspace manifest and lock file, the toolchain, `deploy/relay/` and `relay.yml`. Not the Build: no commit. `/about` states both the Relay build and the relay's Build version, `X.Y.N` like Bowerbird's. A new one is built, published and deployed; the deploy waits until `/about` names it. [relay.md](relay.md). |
| Install id | `InstallId`, `VERSION_HEADER`, `INSTALL_HEADER` | `install_id`, `install_rotate`, `bowerbird-install`, `bowerbird-version`, `/stats` | An install's random id, made at its first start and kept in the state folder. Rotate (`install_rotate`) makes a new one at once; the relay counts it as a new install. Sent with the version on every call to a relay, never to a source asked directly. The hosted relay counts the installs that call it, per day and per version, by it, and keeps no path beside it. |
| Tracker state | `TrackerState`, `trackerState` (ui) | `unset`, `off`, `sign_in_held`, `refused`, `paused`, `failing`, `down`, `signed_in`, `working`, `not_read`, `ready` | One word for a Tracker on Settings > Trackers, the first that holds. `not_read`: no Site session or key answer held, and no Feed poll, search or link has worked (`feed_list` `worked_at`, stored, so a restart keeps it), so nothing says it works. `unset` is not in `tracker_list` (Client state's `off`); `off` is its item's `site.on: false`. |
| Standing | `Standing`, `StandingDetail` | `standing`: `none`, `signed_in`, `working`, `refused`, `sign_in_held` | What Bowerbird holds of a Tracker's Access as it is now: a form Sign-in's Site session or Sign-in hold, else the site's last answer to its key (a page, or `signed_out`); `none` when no Site session, hold or key answer is held. The key's answer is kept in memory only. |
| Indexer protocol | `IndexerProtocol` | | What the engine asks of an Indexer: a query into Releases, a Feed page, a Release's link, a search's terms. |
| Adapter | `Adapter`, `AdapterId`, `Adapters`, `AdapterIndexer` | `adapter`, `adapter_list`, `adapter_contract` | A header and its Script that convert a site's pages into Listings; built in (`tracker_one`, `tracker_two`, `tracker_three`) or Config, where an agent adds one ([adapters.md](../adapters.md)). Bowerbird sends every request. |
| Indexer test | `IndexerTest`, `IndexerTestInput` | `indexer_test` | Calling a Tracker's site live without saving: one page for an unsaved Tracker, or one Feed page with `feed`. `adapter` and `tracker` are unsaved items; `feed` reads the Feed's first page instead of searching. |
| Adapter check | `AdapterCheck`, `AdapterProblem`, `AdapterProblemKind`, `Indexers::check_save`, `Indexers::check_saved`, `ListedCheck` | `adapter_check`, `problems`, `passes`, `hosts_added`, `check` | What is wrong with an Adapter, with no network: its header, its source, and what each fixture and handed Recorded response yields against what it should. A save of an `adapter` runs it. Reads Passes, or Fails with its problem count. |
| Adapter contract | `AdapterContract`, `AdapterContractFunction`, `AdapterContractHostFunction`, `AdapterContractFailure`, `AdapterContractLimits`, `AdapterContractBuiltIn`, `AdapterContractParts`, `AdapterContractBody`, `AdapterContractAdapter` | `adapter_contract`, `guide`, `text` | What an Adapter is written against, served from the tables the host registers and enforces. Not the Contract check. |
| Adapter copy | `BasedOn`, `Adapter::built_in_changed` | `based_on`, `hash`, `built_in_changed` | An added Adapter saved from a built-in, naming it and the SHA-256 of its YAML then. Built-in changed: that built-in now ships other YAML, and the copy reads so. Not a Placement method's `copy`. |
| Used by | `ListedAdapter::used_by`, `AdapterContractAdapter::used_by`, `Indexers::used_by`, `SecretEntry::used_by`, `SecretUse` | `used_by` | What names a thing: the Trackers naming an Adapter, on or off; the Config items naming a Secret. |
| Last use | `LastUse`, `Secrets::last_use`, `Secrets::get` (`peek` reads without one) | `last_use`, `at`, `by`; Last used, By | When a Secret's value was last read to be used, and what read it, as a `SecretUse`. In memory alone, since start. |
| Sign-in | `SignIn` | `sign_in`, `form` | How an Adapter's site knows who is asking: the form `login` posts. Not a Sign-in method. |
| Site session | `SiteSessions`, `SiteSession`, `DaysSignIns`, `SignIns`, `SignInKind`, `SIGN_INS_PER_DAY` | `⟦access:session.<cookie>⟧`, `session_cookie`, `indexer_site_session`, `sign_ins` | The cookies a form Sign-in got, kept per Tracker in memory alone; the UTC day's sign-ins are stored (`DaysSignIns`), so a restart keeps the count but not the cookies, and the first sign-in after a start is outside it (`SignInKind::Free`, `SiteSession.start_signed_in`); the Adapter's `session_cookie` is the one that proves it worked. `SiteSessions` also keeps each key Tracker's last answer (Standing). Not a Session. |
| Sign-in hold | `SignInHold`, `HoldWhy`, `SignInHoldRecord` | `sign_in_hold`, `sign_in_hold_clear`, `sign_in_hold_cleared`, `since`, `why` | No form Sign-in is tried for a Tracker until a person clears it. |
| HTML node | `HtmlNode` | `html()` | A parsed HTML page in an Adapter, read with a selector subset. |
| Hosts | `Hosts` | `hosts` | The only hosts an Adapter's requests and links may reach. |
| Site request, Site response | `SiteRequest`, `SiteResponse` | `request`, `response` | What an Adapter asks Bowerbird to send, and what came back, secrets as markers. |
| Search terms | `SearchTerms`, `IndexerProtocol::search_terms`, `SiteRequest::terms`, `engine::asked_terms`, `release_spelling` | `terms` | The words or filter a search sends a Tracker; an Adapter's `search_request` names them. Served for every search with the Releases it brought. The name in them is the Title's as `release_spelling` writes it (3.33). |
| Page token | `PageToken`, `FeedPage` | `next` | Where the next Feed page starts, as the site said. |
| Typed failure | `FAILURES`, `Failure` | `signed_out`, `site_said`, `changed`, `challenge` | What an Adapter throws to say why a page or sign-in failed. |
| Challenge | `bowerbird_http::is_challenge`, `HttpError::Challenge` | `challenge` | A second factor, CAPTCHA or browser check a site puts in front; Bowerbird never answers one. A challenge page (`cf-mitigated: challenge`) is one, read by the host. |
| Parser | `Parser` | `parser` | Release name to fields: `FilmParser`, `ShowParser`. |
| Rule | `RULE_CHAIN` entries | `rule` | Accept or reject a Release, whatever its Profile. |
| Download client | `DownloadClient`, `DownloadClientNow`, `ClientDownload`, `DownloadSummary` | `download_client`, `download_list`, `client`, `seeding_since` | Adds, reads and removes Downloads in its category. |
| Client state | `ClientState`, `OperationError.client_state` | `off`, `down`, `refused`, `error`, `ready` | Where the download client stands. `error`: it answers but would not add, or stopped a Download on its own error. |
| Processor | `Processor` | `processor` | Makes new files from a Download's into the Unpack folder, never changing the Download. The one is Unpack. |
| Container reader | `ContainerReader`, `HeaderReader`, `Container`, `Picture`, `Color` | `container_reader` | Reads a video's container headers without decoding: Matroska, MP4, AVI and MPEG-TS (M2TS too). `Tracks` is every track its headers state: the first video track (`VideoTrack`: codec, bit depth, frame rate), each audio track (`AudioTrack`: codec, channels, language, Atmos, default, commentary, name) and each subtitle track (`SubtitleTrack`: format, language, forced, hearing impaired, commentary, default, name). A fact they do not state is not known. `AudioFrame` is what an audio track's first frame states: channels, Atmos and the DTS kind. `Color` is what its headers say of HDR: the container's, or else the video stream's sequence header or a codec that carries 8 bits, and the stream's first frame (`FrameColor`, a video frame, not the UI Frame; `FirstFrame` is its signals plus its own sequence header's color). `Color::silent`: headers read through the first frame that state no color at all, so not HDR; a name's HDR word still wins. |
| Matcher | `bowerbird_library::match_files` | `matcher` | Files to Parts. |
| File match | `bowerbird_library::FileMatch` | | A file the Matcher assigned to a Part. |
| Placer | `Placer` | `placer` | Puts files in the Library. |
| Sink | | `sink` | Sends Events out from the event log, by its own cursor: the Jellyfin sink. |
| Unpack folder | `Engine::remove_unpack_folders` | | The hidden `.bowerbird-unpack-<job id>` at the root of a Job's Media path, where its Processor writes. |
| Move folder | `moving::move_folder_name` | | The hidden `.bowerbird-move-<task id>` at the destination Media path's root, where a move Task's copy is written before the rename; removed on failure and at start. |
| Unpack | `Unpack` | `unpack` | The Processor that extracts videos from RAR and zip archives. |
| Unread archive | `Unread`, `Processed::Done::unread` | | An archive the Processor could not read: damaged, encrypted, or a form it does not read. Its size counts every volume. It refuses the Release only when it may hold a wanted video. ([why](process.md#an-archive-refuses-only-when-it-may-hold-a-wanted-video)) |
| Verify | `verify` | `verify` | Checking each matched video's container before Place: readable, long enough for its running time (a film) or not a sample, meeting a Level at its real resolution and length, with audio in a taken language where its tracks state every one, and, under the Matching settings, with audio that is not all commentary and a running time near the held file's or the listed one. |
| Unchecked | `Unchecked`, `plugin::unchecked`, `ReadFailure` | `unchecked`, `engine.place_unchecked`, `cannot_open`, `empty`, `cut_short`, `unreadable`, `declared_bytes` | A video whose container Bowerbird did not read. `empty`: 0 bytes. `cut_short`: its container says it is larger (`declared_bytes`) than it is, a download that never finished. `unreadable`: its container will not parse; a held file's, at two scans in a row. `cannot_open`: the file will not open; a held file's, at two scans in a row. A held file that will not open warns but still holds its Part. |
| Incomplete | `Incomplete`, `Incomplete::of_held`, `media_file::incomplete` | `file_incomplete` | A video that is not whole, with no doubt in it: its container says more bytes should be there, or a film runs under half the time listed for its Parts ([why](process.md#too-short-only-with-no-doubt-in-it-and-a-warning-when-it-is)). An empty one out of an unpack is a failed unpack. A Library file whose container will not parse is one too ([why](process.md#an-unreadable-library-file-is-incomplete-an-unreadable-download-is-only-refused)); one that will not open only warns (`Incomplete::holds_nothing`). Not the Library's Incomplete filter (`TitleFilter::complete`). |
| Longer | `Longer`, `media_file::longer`, `file_longer::warn_scanned`, `file_longer::warn_placed`; `LENGTH_LABEL.longer` | `file_longer` | A held film that runs half again the time listed for its Parts or more: most likely another film under its name ([why](process.md#a-held-film-half-again-its-listed-time-only-warns)). It only warns. The file's row reads Longer, the word Change match gives an entry listed longer than the file. Not Incomplete. |
| Refuse | `Processed::Refused` | `rejected` | Giving up on a Release whose bytes are wrong or that cannot give its Parts what it claimed; it becomes a Refusal. |
| Blame | `Blame`, `cannot_read` | | Who acts when a finished Download's file fails to read. `Release`: the bytes are wrong; a video's Release is refused, and an archive is left an Unread archive. `Person`: Bowerbird cannot read the file at all (not where the client says, a permission, the disk), and the Part needs help. |
| Fake | `Fake<Trait>`, e.g. `FakePlacer`; `FakeFeed` | | An in-memory plugin for tests, in `bowerbird_core::fake` behind the `fake` feature. |
| Wait | | | How a test waits: for a condition up to a deadline, never for a length of time. |
| Local run | | `local/` | Bowerbird built from this checkout beside a real qBittorrent, to check what CI does not (#456). |

## Crossing the plugin points

The data the plugin-point traits take and return. `Release`, `ParsedRelease`, `Profile` and `ExternalIds` are at the `bowerbird_core` root; the rest sit beside their trait in `bowerbird_core::plugin`.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| External ids | `ExternalIds` | `ids` | A Title's or Release's ids in outside databases: `tmdb_id`, `imdb_id`, `tvdb_id`. |
| Title query | `TitleQuery` | | What a Metadata source is asked: Kind, name, year. |
| Title metadata | `TitleMetadata`, `PartMetadata` | | What a Metadata source knows about a Title and each of its Parts. |
| Show status | `ShowStatus`, `Title::status` | `status` | Whether a show is `continuing` or `ended`. |
| Show type | `ShowType`, `TitleFacts::show_type`, `Title::show_type` | `show_type`, `suggested_tags` | What sort of show the source says it is (`scripted`, `talk_show`, …); a Tag and, through `tag::suggested`, a suggested Tag, nothing more. |
| Release dates | `ReleaseDates` | `release_dates` | When a Part comes out: `cinema`, `digital`, `physical`, or `air`. Not a Release. |
| Search query | `SearchQuery` | | What the Search stage asks every Tracker: `film` or `show`, a show's Numbering Tag as `air_date` or `absolute`. |
| Download link | `DownloadLink` | `link` | Where a Release is fetched from, secrets as markers. Its Indexer fetches it. |
| Access | `Access` | `access` | A Tracker's named secret values, resolved from its Config. |
| Link Access | `LinkAccess` | `link_access` | Secret values a site puts in its own links, taken from its answers and kept in memory. |
| Plain parameter | `Adapter::plain_params`, `Contract::plain_params` | `plain_params` | A query parameter an Adapter names as no secret (`id`); a link's other query values must be Secret markers. |
| Listing, Listing page | `Listing`, `ListingPage` | `listings`, `next` | The contract: one release as a site reports it, and what one Site response yields. |
| Recent Site responses | `RecentResponses`, `RecentResponse` | `indexer_response`, `responses` | An Adapter Indexer's last 4 Site requests and responses, in memory, for repair. The Adapter page labels them Recent answers. |
| Recorded response | `RecordedResponse`, `RequestFunction`, `TestedResponse`, `Yield`, `run_recorded` | `responses`, `yields` | A Site response, real or hand-written, with the function it answered, and what the Adapter yields on it with no network. |
| Adapter fixture | `AdapterFixture`, `FixtureExpect`, `FixtureName`, `FixtureSource` | `adapter_fixture`, `adapter_fixture_keep`, `expect`, `at_least` | A Recorded response kept with an Adapter under a name, and what it should yield. A built-in Adapter's come from the binary, read only. |
| Listing report | `ListingReport`, `ListingDrop` | `listings`, `read`, `dropped` | What the Contract check made of one Listing in `indexer_test`. |
| Site id | `Listing::site_id` | `site_id` | The site's own torrent id. |
| Contract check | `Contract`, `Checked`, `DropReason`, `Dropped` | `dropped`, `bowerbird_indexer_listings_dropped_total` | Turns Listings into Releases, dropping and counting those that break the contract. |
| Secret marker | `SecretMarker` | | What stands for a Tracker's secret value at rest and in logs (`⟦access:api_key⟧`), or for a value a link may not carry, named by where it sat (`⟦access:query⟧`). |
| Filled link | `FilledLink` | | A Download link with its markers filled: what goes in a request and nowhere else. |
| Fetched link | `FetchedLink`, `TorrentFile` | | What the Indexer's fetch gives the download client: a torrent file or a magnet. |
| Candidate | `Candidate` | | What a Rule reads: the Release, its Parsed release and the Title. |
| Decision | `Decision` | `decision` | One Rule's Verdict and reason for one Release. |
| Verdict | `Verdict` | `verdict` | `accept` or `reject`. |
| Rule chain | `RULE_CHAIN` | | The fixed Rules every Release passes. Crate `bowerbird-rules`. |
| Chain decision | `ChainDecision`, `RuleDecision` | `rules[]` | What the whole Rule chain says about one Release. |
| Chain settings | `ChainSettings`, `ChainSettingsOf` | `engine.languages`, `engine.place_unchecked`, `matching.skip_names_in_other_languages`, `matching.refuse_unrelated_name`, `matching.refuse_extras` | The settings the Rule chain reads, from one snapshot. |
| Name checks | `NameChecks`, `MatchingSettings::names`, `NAME_NOT_THE_TITLES`, `ALIAS_WITHOUT_YEAR` | `matching.skip_names_in_other_languages`, `matching.refuse_unrelated_name`, `matching.refuse_extras` | The `matching` switches a Release's name is judged by, all on by default: names count by language, a Release whose id agrees is still refused for a name none of the Title's, and a Release named as extras is refused. |
| Built-in Profile | `builtin_profiles` | | `4k-web`, `4k`, `4k-bluray`, `1080p`, `1080p-bluray`, `any`; a Config Profile of the same id replaces one. |
| Profiles | `Profiles`, `CompiledProfile`, `ProfileSummary` | `profile_list` | Every Profile by id, compiled; listed with its origin. |
| Profile check | `ProfileCheck`, `LevelCheck` | `profile_check`, `release_name`, `part_count`, `lacked`, `why`, `rule_reason`, `language_judged` | Judging a release name or Quality against a Profile, Level by Level, and a name by the Rules that read it alone. |
| Upgrade | `CompiledProfile::upgrade`, `CompiledProfile::upgrade_when_done`, `Upgrade`, `WantFacts::upgrades`, `WantState::done`, `Looking` | `upgrade`, `is_upgrade`, `upgrading`, `wants_better`, `looks_for_better`, `unmet` | A Release that replaces a media file of a Want: a higher Level, a better Language standing (once fulfilled, only while `engine.upgrade_language_when_done` is on), a score at least the Minimum increase higher, or any Level for a file meeting none. A fulfilled Want takes one from a Feed or an ask; the backlog search takes only the off-target ones, last. A Feed judges every held file, wanting better or not (`feed_replaceable`). A Title with no Want, or a canceled one, is never upgraded (not Locked: no flag is set). A Title is `upgrading` from Search on; a done Want takes a working word only past Decide and never for a Shadow choice, since until then nothing may come. |
| Client download id | `ClientDownloadId` | `client_download_id` | A download client's own id for a Download. |
| Info hash | `InfoHash`, `Release::info_hash`, `TorrentHashes` | `info_hash`, `info_hashes` | A torrent's v1 id, lowercase hex; for v2 or hybrid, the SHA-256 one cut to 20 bytes (#457). A hybrid has both; `TorrentHashes` is the hashes a torrent file carries. |
| Download figures | `DownloadFigures`, `downloadFigures` | `reported_state`, `bytes`, `bytes_done`, `bytes_per_second`, `upload_bytes_per_second`, `seconds_left`, `seeders`, `leechers`, `bytes_downloaded`, `bytes_uploaded`, `ratio` | What a client reports of a Download beyond state and progress. `downloadFigures` picks the speed and seeders every page shows. |
| Download state | `DownloadState` | `state` | `queued`, `downloading`, `paused`, `completed`, `error` (the client stopped it on its own fault; it waits). |
| Download progress | `DownloadProgress` | `Job::download`, `downloads`, `reported_at` | A running Download as its client last reported it, with its Parts. |
| Stopping | `DownloadProgress::stopping`, `DownloadSummary::stopping` | `stopping` | A running Download where every running Job that holds it has had all its Parts go `skipped` (a canceled Want, a narrowed Scope, a removed Title's). Those Jobs let go of it at the worker's next round. A skipped Part keeps its progress, marked, only while a running Job holds it with that Download (`want::set_stopping`, #1905, #1954). Otherwise the progress is dropped. |
| Live read | `Engine::read_live_progress`, `Engine::keep_states` | | Every running Download read every 2 s while a Live stream is open. Only a new state is stored (`Engine::keep_states`, [why](engine.md#every-read-of-the-client-stores-a-new-state-2429)). |
| Download file | `DownloadFile` | `files[]` | One file of a Download, or one a Processor made: path and bytes. |

## Indexers

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Feed | `Feed`, `IndexerProtocol::feed_page` | `feed`, `feed_list`, `feed_poll` | An Indexer's list of its newest Releases, polled by the `feed_poll` Schedule. |
| Cursor | `Cursor` | `cursor` | The newest Release a Feed's last complete poll processed. |
| Gap | `Event::FeedGap`, `FeedRow::catching_up_since`, `FEED_GAP_LABEL` | `gap_open`, `feed_gap` | A poll that did not reach its Cursor within 10 pages. The gap stays open, and the backlog search hurries, for `trackers.backlog_catch_up_hours`. |
| Backlog search | `BacklogSearch`, `pacing::backlog_queue`, `pacing::search_groups`, `backlog_search::read`; stored in the `comb` table | `trackers.backlog_search` | The worker's steady search over everything missing or wanting better, one search per `trackers.backlog_search` Span (a season's due Parts are one search), the longest unsearched first. Not a Schedule. A season search's leftovers are searched alone next. |
| Seen | `feed::SEEN_FOR` | `release_seen` | A Release id a Feed showed: not judged again for 14 days. |
| Feed reject | `FeedReject`, `feed_reject::for_title` | `feed_reject` | A Feed Release Decide turned down for a Title with an open Want, one its Tracker is not used for (Passed over), or one naming an episode its show does not list (Not listed). Not a Refusal. Keeps the `ids` its Tracker gave, so `release_explain` matches it again by them. Kept 14 days, at most 200 per Title. `compare_list` reads them. |
| Daily quota | `RateLimit::quota`, `Quota`, `QuotaToday` | `quota`, `used`, `reserved`, `left`, `resets_at` | Calls a Tracker may take from 00:00 UTC to the next. |
| Category | `Release::category`, `Listing::category` | `categories`, `site_categories`, `every_category`, `category` | A site's own word in an Adapter's header, mapped to a Kind. A Release keeps the one it was listed under, as the site names it (`hd_dub`, Tracker Two's `22`), and the audio language it states (`Release::category_language`). |

## Parsing

What the Parser reads from a Release name.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Parsed release | `ParsedRelease` | `parsed_release` | Everything one Release name says. Its titles are names as written, not Titles. |
| Absolute number | `AbsoluteNumbers` | `absolute_numbers`, `absolute` | A Part's position across all seasons, as anime names it: the source's own, else counted. |
| Air date | | `air_date` | The day a daily show's Part aired, `YYYY-MM-DD`. |
| Season pack | | | A Release of whole seasons (`ParsedRelease::is_season_pack()`); not chosen for one missing episode unless taken by hand. |
| Extras | `ParsedRelease::extras`, the Rule `reject_extras` | `extras` | A show Release of bonus material: a season then `EXTRAS`, `Bonus`, `Featurettes` or the like, and no episode number. It holds no Part and is no Season pack. |
| Batch | | | An anime Release of a range of Absolute numbers, `(01-12)`; not a Season pack. |
| Season part | | `season_part` | The `2` of `S03 Part 2`: some of a season's Parts, not saying which. |
| Quality | `Quality` | `quality` | What a Release or media file has: source, resolution, modifier, codec, HDR, audio, 3D, interlaced, and size per Part. No ranking in it. |
| 3D | `Quality::three_d` | `three_d` | A stereoscopic picture: full 3D, side-by-side or over-under. Written `3D` in one word. No Profile takes it. |
| Interlaced | `Quality::interlaced` | `interlaced` | Named with an `i` height, as `1080i`. No Level reads it. |
| Quality words | `bowerbird_core::words`, `qualityLabel` (UI) | | The one way a Quality is written for people: `Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8GB`. |
| Source | `Source` | `source` | Where the video came from: `cam` … `blu_ray`. A cam, or cinema recording, is any of `cam`, `telesync`, `telecine`, `workprint` (`pre_release`); no Profile takes one. |
| Resolution | `Resolution` | `resolution` | `480p` (all SD below 576), `576p`, `720p`, `1080p`, `2160p`. |
| Modifier | `Modifier` | `modifier` | What was done to the source: `remux`, `disc`, `raw`, `screener`, `regional`. |
| Revision | `Revision` | `revision` | How often a release was redone (PROPER, REPACK, `v2`); ranks equals, never makes an upgrade. |
| Codec | `Codec` | `codec` | A video codec, as a Release's name or a file's video track states it: `h265` … `vp9`. |
| HDR | `Hdr`, `Hdr::of`, `Hdr::facts` | `hdr` | Two facts in one value: Dolby Vision or not, and the HDR base. `hdr10`, `hdr10_plus`, `hlg`; `dolby_vision` (no base); `dolby_vision_hdr10`, `dolby_vision_hdr10_plus`, `dolby_vision_hlg`. |
| Audio | `Audio` | `audio` | An audio format, as a Release's name or a file's audio track states it: `aac` … `pcm`. A name reads every DTS-HD as `dts_hd`; only headers tell `dts_hd_ma` and `dts_hd_hra` apart. |
| Hardcoded subs | `HardcodedSubs` | `hardcoded_subs` | Subtitles burned into the picture. |
| Release group | `group::Group`, `Blanked` | `group` | Who made a Release, usually the `-GROUP` suffix. Never read for quality, revision, subtitles, 3D or language: every reader of those takes the name with it blanked. |
| Edition | | `edition` | A cut of a film, as written: `Director's Cut`, `IMAX`. |
| Language | `Language` (`Language::from_code` reads a metadata code), `Spoken` (its place on Languages and whether it is stated alone), `ReleaseLanguage` (a language a Release holds and its `LanguageFrom`), `release_explain`'s `languages` | `language` | An audio language; `original` is the film's own. `not_english` is a Category's, naming none but English: a dub only of a Title whose own languages are all English. A Release holds every one its name states and its Category's (`Languages::audio`); with none stated, `original`. `LanguageFrom` says where each came from: `name` or `category`. `languages` lists what is stated, empty when nothing is; the `languages` Rule reads a film's own language, and an empty list, as `original`. It is in the one of them earliest on Languages, else the first. |
| Languages | `Languages`, `EngineSettings::languages` | `engine.languages`, the Rule `languages` | The ordered list of Languages taken. An earlier one ranks first inside a Level. |
| Language standing | `rank::standing`, `Spoken::alone`, `Languages::spoken_of`, `DecidedBy::Language`, `EngineSettings::upgrade_language_when_done`, `WhenDone` | `language` (`decided_by`), `engine.upgrade_language_when_done` | How a Release or file ranks by language inside a Level: an earlier Language first, then a name stating that Language alone over one stating another too. A name saying `MULTi`, `DUAL` or German `DL`/`ML` (`ParsedRelease::several_tracks`) states others, listed or not. Choosing and an Upgrade compare it alike; a done Want upgrades to it only while `engine.upgrade_language_when_done` is on. |

## Import

Bringing over what a person's Radarr and Sonarr hold: once, or in Shadow every hour and their additions at each poll (Compare poller). Crate `bowerbird-import`. Not the Library scan.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Import | `Importer`, `import_item`, `ImportCounts`, `ImportState`, `Event::ImportFinished`, `Nudge::Import` | `import_check`, `import_run`, `import_get`, `counts`, `files_moved`, `import_finished` | Reading a Radarr, a Sonarr or both into the Library, once or, in Shadow, every hour and their additions at each poll (Compare poller), never writing to them. [import.md](import.md). |
| Import source | `ImportSource`, `ApiKey` | `radarr`, `sonarr`, `radarr_url`, `radarr_api_key`, `sonarr_url`, `sonarr_api_key` | Radarr (films) or Sonarr (shows), read over its v3 API. The Import never stores its key; a Compare connection stores its own. |
| Source item | `SourceItem`, `SourceFile`, `ShowMonitoring` | `monitored` | A film or show as its source holds it. |
| Skip reason | `SkipReason`, `SkippedItem` | `skipped`, `skipped_by`, `no_ids`, `removed`, `files_elsewhere`, `unmonitored`, `nothing_wanted`, `ended`, `locked` | Why a run left a film or show out, kept per item in `import_get`. Not the Part state `skipped`. |
| Root folder | `SourceItem::root_folder`, `RootFolders`, `RootFolderFound` | `root_folders`, `radarr_root_folders`, `sonarr_root_folders` | The folder a source keeps a film or show under, as the source sees it. Not a Media path. |
| Source profile | `SourceProfile`, `ProfileMapped`, `SourceItem::quality_profile` | `profiles`, `unlike`, `upgrades` | A source's quality profile, the built-in Profile its items take, and whether the source upgrades them. |
| Outside every Media path | `MediaPaths::locate` | `outside`, `files_outside` | A file a source holds under no Media path: counted, never adopted. |

## Compare

Compare: in Shadow, Bowerbird's Shadow choices set against what Sonarr and Radarr grabbed. Crate `bowerbird-compare`; the engine never calls it. [compare.md](compare.md).

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Compare connection | `CompareSettings`, `Connection` | `compare` (the settings section), `compare.sonarr.url`, `compare.sonarr.api_key`, `compare.radarr.url`, `compare.radarr.api_key` | A stored Sonarr or Radarr: its address in settings, its key a Secret under `compare.`. On Settings > Connections; setup's Start in Shadow saves it with `serve.mode`. |
| Compare test | `Arr::reach`, `Reached` | `compare_test`, `ready`, `down`, `refused`, `wrong_app` | One call to a stored connection's `/api/v3/system/status`, answered in the Client state's words, as a `Reached` (bowerbird-core, shared with the Jellyfin test); `wrong_app`: something else answered. |
| Compare poller | `Poller`, `POLL_EVERY`, `IMPORT_EVERY`, `Nudge::Compare`, `WarningKind::HistoryUnreadable`, `Importer::run_added` | `compare`, `history_unreadable` | Shadow's own loop: reads each stored connection's history at start and every 15 minutes, imports what they added since the last import, searches (Compare search), and runs the whole Import again every hour. Not a Schedule. Nudges `compare` after each poll. A read that fails raises `history_unreadable` for that source (at start, after the Start tries for no answer or an error answer); its next read closes it. |
| Compare page | `Compare`, `pairLines`, `comparedLines`, `showsCompare` | `/compare` | The page over `compare_list`, in Activity's place in the header while in Shadow. Three columns: the Title and Parts, their cell, Bowerbird's cell. A Shadow choice and a grab within an hour share a line. A Differed row marks only the parts that differ. |
| Compare record | `CompareRecord`, `RecordKind`, `ComparedPart` | `compare_record`, `grabbed`, `imported`, `failed`, `deleted` | One record of their history the comparison reads, keyed by source and their record id; `deleted`: their file replaced by an upgrade. |
| Grabbed from | `GrabbedFrom` | `grabbed_from`, `feed`, `search`, `pick`, `push`, `score` | What found their grab, from their `releaseSource`: their RSS sync, their search, a person's pick from their list, or a push from outside. Not Bowerbird's Feed, Search or Pick Release. `score`: the custom format score their history gives the grab or import. |
| Read point | `compare_record::read_to` | `compare_read`, `read_to` | How far a source's history is read: its newest record, or when reading began. |
| Read back | `READ_BACK` | | A read of a source that never answered, from 30 days back. |
| Began reading | `compare_search::began` | `compare_began`, `began_at` | When a source's history was first read. No grab before it is searched for, though the first read goes back 30 days. |
| Compare search | `CompareSearch`, `compare_search::due`, `Engine::release_list_held_at`, `RuledOutBy::Search` | `compare_search`, `seen`, `search` | Compare's one search of a Title's Trackers for a grab of theirs Bowerbird has no choice for, through the Release list's operation judged against the file held at their grab. Its pick is a `BowerbirdLine` with no `job_id` (would take on the page). `seen: false` on their line: every Tracker answered and none listed their Release (Not seen on the page); null when the search was refused or a Tracker failed. |
| Last read | `compare_record::last_read`, `CompareRead`, `CompareReads` | `compare_last_read`, `read_at`, `reads`, `late` | When a source's history last answered. `late`: over two polls ago, or never since its first poll began. On the Compare page as Late. |
| Compare row | `CompareRow`, `CompareFirst`, `TheirCell`, `BowerbirdCell`, `TheirLine`, `BowerbirdLine` | `compare_list`, `first`, `theirs`, `bowerbird`, `lines`, `nothing` | One film, or a run of episodes, joined by TMDB id or by TVDB id with season and episode. Each side's cell holds its lines, and `nothing`: why it chose nothing. `first`: which side chose first, and by how long. |
| Named (Compare) | `NamedNumbers`, `namedWords` | `named`, `named_differs` | What the Release name of their grab numbers, as its Kind's Parser reads it. `named_differs`: its season and episode are none of the row's, the scene numbering gap (#1518). |
| Compare outcome | `CompareOutcome`, `CompareCounts` | `outcome`, `matched`, `differed` | A Compare row's one word, below. |
| Differs | `CompareDiff`, `CompareDiffCounts` | `differs`, `differed_by`, `release`, `quality`, `hdr`, `tracker`, `size`, `bowerbird_nothing`, `their_nothing` | What differs between the two sides' latest choices on a Differed row, each a field the page marks: in both cells, or for `bowerbird_nothing` and `their_nothing` the one side's Nothing. Quality: the source, resolution or remux the two names read to. HDR: the HDR the two names read to, or that one reads none; a line with none reads SDR. Tracker: their indexer's name does not hold the Tracker's id. Size and Tracker differ only when both sides give them. `bowerbird_nothing`: only they grabbed; `their_nothing`: only Bowerbird chose. |
| Bowerbird's nothing | `BowerbirdNothing`, `BowerbirdNothingCounts`, `SameAsTheirFile` | `nothing`, `bowerbird_nothing_by`, `not_wanted`, `not_matched`, `not_listed`, `refused`, `ruled_out`, `choosing`, `same_as_their_file`, `not_seen` | Why Bowerbird chose nothing where they grabbed, read at the time of the call, but for the file held at their grab. A kept Compare search that every Tracker answered comes first; otherwise the first that holds, below. |
| Choice kind | `ChoiceKind`, `ChoiceKindCounts` | `kind`, `choice_by`, `missing`, `higher_level`, `same_level` | What a Shadow choice does for its Part: fills it, or replaces the file held at the choice from a higher Level or the same one. `choice_by` counts the rows they chose nothing on. Not a media Kind. |
| Their nothing | `TheirNothing`, `TheirNothingCounts`, `FileCutoff`, `their_nothing` | `nothing`, `their_nothing_by`, `compare_cutoff`, `compare_cutoff_read`, `met`, `not_met`, `no_file`, `not_read`, `not_connected` | Why Sonarr or Radarr chose nothing where Bowerbird chose: no grab in their history, and what the hourly Import last read of their file. Met or Not met: its `qualityCutoffNotMet`. No file. Not read: no whole read yet, or no ids to join their file. Not connected: no source stored for its Kind. |
| Ruled out by | `RuledOutBy` | `by` | Who judged a Ruled out Release: a Job, a Feed whose reject `release_explain` judges again now unless Passed over or Not listed, or a Compare search. Not the Rules' `RuledOut`. |
| Compare verdict | `CompareVerdict`, `CompareVerdictCounts`, `TurnedDownCount`, `bowerbird_rules::judge`, `OnDisk`, `compareVerdictWords`, `verdictCounts` | `verdict`, `not_seen_by`, `takes`, `turned_down` (`by`, `turned_down_by`), `other_title`, `other_part`, `size_unknown` | What Bowerbird makes of a Not seen row's Release, judged now as `release_explain` judges a name, with the stored Title and the file held at their grab: Takes, Turned down (by a Rule, `level` or `upgrade`; counted with `RuledOut::short`), Other Title, Other episode, Size unknown (`Unmet::Unsized`: no size per hour from their grab, the files it imported or the running time). Not the Rules' Verdict. |

| Outcome | snake_case | When |
|---|---|---|
| Matched | `matched` | Both chose, and their latest choices have the same name, case aside; or they grabbed and Bowerbird's nothing is Same file, with nothing else differing. Not a Want's Matched (metadata match). |
| Differed | `differed` | Their latest choices differ, or one side chose nothing. |

| Bowerbird's nothing | snake_case | When |
|---|---|---|
| Not wanted | `not_wanted` | No Title or no Want has the id, its Want is canceled, the Part is outside the Want's Scope, or the Want looked for nothing better than the file held at their grab. |
| Not matched | `not_matched` | Its Want waits for a metadata match. |
| Not listed | `not_listed` | No Part has the episode yet, and the Want's Scope takes it once a refresh lists it; or, where it would read Not seen, its Part was made after their grab and its Title before. Also `FeedReject::not_listed`: a Feed Release kept because the source still did not list it after a refresh past the File cache at the poll (`Engine::refresh_not_listed`); Compare reads it as ruled out for that reason. |
| Refused | `refused` | A Refusal names their Release. |
| Ruled out | `ruled_out` | A Job judged their Release and took another or none for a cause other than `not_upgrade`, or a Feed showed it and Decide turned it down or passed it over, or a Compare search listed it and would take another or none. |
| Choosing | `choosing` | A Job judged their Release and is still choosing. |
| Same file | `same_as_their_file` | A Job judged their Release and ruled it out as `not_upgrade`: no better than the file held. Both sides kept one file, so the row reads Matched. |
| Not seen | `not_seen` | No Refusal, Job judgment or Feed reject names their Release, or a Compare search that every Tracker answered did not list it. It carries a Compare verdict. |

## Operations and surfaces

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Operation | `Operation` | `operation` | One capability, defined once, reachable from every surface. |
| Registry | `Registry`, `Reply` | `registry` | Holds every Operation; the single dispatch path. |
| Operation spec | `OperationSpec` | | A registered Operation with its types erased: name, description, schemas. |
| Surface | | `surface` | A way to reach Operations: REST or MCP. |
| Caller | `Caller` | `caller`, `by`, `callers` | Who is calling: a User by a Session (`OidcUser` when OIDC made it), or a Token. An Event's `by` is its Caller, or none when Bowerbird acted alone; a Task's is `OWN` instead. |
| Call context | `CallContext` | | Per-call input besides the arguments: the Caller. |
| Operation error | `OperationError`, `ErrorKind` | `error`, `kind` | The one error shape: kind, message, hint. The hint is for agents. |
| Page | `Page`, `Offset`, `Limit`, `bowerbird_core::page` | `offset`, `limit`, `items`, `total`, `next_offset` | How every list answers: `items`, `total`, `next_offset`. Not a UI page. |
| Load on scroll | `usePagedList`, `MoreOnScroll` (UI) | | How every list read a page at a time grows: its next page is read as its end nears the window, or the end of its own box for a list with another below it. |
| Filter chip | `FilterChips`, `chipsOf`, `NoMatches` (UI) | | One active filter shown above a list, removable alone; Clear filters removes them all, shown for two or more while the list has rows (an empty filtered list shows `NoMatches`). |
| Text filter | `TextFilter` (UI) | | A filter typed into a box (name, Tag, year): it applies once the text reads as a value, after a pause or on Enter, and an emptied box takes it off. |
| Filter bar | `FilterBar` (UI) | | A list's filters: the name box and sort sit in the toolbar, one Filters button opens a row with the rest at every width, and the Filter chips show what is on. |
| Joined | `Joined`, `SEPARATOR` (UI) | | Figures joined by " · " in one span, with a no-break space before each dot, so a stacked cell keeps single spaces and no line starts with a dot. |
| UI | | `ui` | The web app, served at `/`; a client of REST, not a Surface. |
| Event group | `EventGroup`, `GROUP_LABEL` (UI) | `?event=<group or name>` | Activity's Event filter groups: Wants, Downloads, Library, Warnings, Trackers, Settings. |
| Search bar | `SearchBar` (UI) | | The UI's one field for finding a film or show by name. Not the Search stage. |
| Search row | `SearchRow` | | One result of a search by name, as the relay serves it and TMDB's and TheTVDB's search mappings build it: ids, kind, name, year, poster, other names, a show's network, and what ranking reads. No overview; the rest is the Title's lookup. |
| Column table | `ColumnTable`, `Columns` (UI) | | A list's table whose columns keep set widths whatever a row holds, so every table of one kind lines up. Its `Columns.name` is the kind, in `data-columns`, which `narrow.mjs` checks. |
| Page head | `PageHead`, `ListHead` (UI), `ui/src/page-head.tsx` | | A list, settings or form page's head: its heading, one summary (a count, the client's state, a filter), actions at the line's end, tabs on the line below. A list head ends its heading's line with the list's Add. Not a Title's or Want's poster head. |
| Frame | `Frame`, `Frames`, `Bar`, `MAX_FRAMES` (UI) | | One cell per Part on a Library card and a season's strip. Not a video frame. |
| Title card | `TitleCard` (UI) | | A Title drawn as its poster, kind mark, genre, rating, year, state word, count and frames: the same on the Library and Wants. |
| Kind mark | `KindMark`, `KindTag` (UI) | | A film's clapperboard or a show's television, in no color of its own, on every page. `KindTag` adds the word. |
| Type scale | `--type-*` (`style.css`) | | The font sizes a page may use. |
| Settings subpage | `SettingsPage` (UI), `ui/src/settings-homes.json` | `/settings/<page>` | One area of the UI's Settings, with the keys and Config kinds homed on it. |
| Organizer | `Organizer`, `ui/src/organizer.ts` | `/?organize` (the Library's Organize button) | The Library's table of the Titles its filters show, marked for a new Profile, a Media path, Locked or a removal, then applied as one list of Tasks. Settings > Storage holds the Media paths. |
| Tuner | `Tuner`, `TUNER_PATH` (UI), `ui/src/tuner.ts`; `release_rank`, `Engine::rank_releases` | `/settings/tuner` | Settings page of the Points and the Minimum increase (headed Scoring), each Tracker's numbers (headed Tracker Priority) and every Profile, then Fitting: the 10 held Titles whose files arrived last (`held`, sort `added`), each ranked by the engine under what is tried. Edits stay in the page until Apply. A Title ranks its last stored search; opening or adding one searches it. Decide scores every row, a ruled-out one too; the star marks `best`, the one Decide takes, and none shows while the held file is as good. Apply queues one `title.search` per Title the save judges anew, and says how many first (`tuning_save::joint_check`, #2792). |
| Mark | `Mark`, `Marks`, `MarksState` (UI) | | An Organizer row's change waiting for Apply: a Profile, a Media path, Locked, Remove (read Delete while `engine.delete_removed_files` is on), or a file's Replace, Ignore or Unignore (`files`). Kept in the Library page until Apply, until Organize is turned off or until the page is left. |
| Library Doctor | `doctor` (`bowerbird-library`), `RunDoctor`, `Opened`, `FINDINGS_SORT` (UI) | `findings`, `/?organize&sort=findings` | The Organizer's check for wrong files: Run Doctor scans every Media path, then each held file's Findings show on its row and Findings first sorts them up. Adds no judgment of its own ([why](process.md#library-doctor-reads-the-checks-a-scan-already-makes)). |
| Finding | `Finding`, `FindingKind`, `doctor::findings`, `ListedTitle::findings`; UI `FindingWord`, `findingWords` | `finding`, `short`, `long`, `unreadable`, `no_audio`, `duplicate`, `found_minutes`, `listed_minutes`, `other` | One wrong-file reading of a held file, computed when listed: `short` and `unreadable` from `Incomplete`, `long` from `Longer`, `no_audio` from the file's tracks, `duplicate` from a `not_merged` Warning. Never stored. |
| Ignored finding | `doctor::set_ignored`, `FileIgnore` | `finding_ignored`, `file.ignore`, `ignored` | A file whose Findings a person set aside: still listed, read Ignored, untinted and not sorted first. Kept by media file row until Unignore. Not an Ignored path. |
| Replace (mark) | `doctor::ask_replace`, `FileReplace`, `warning::want_parts_again`, `FileMark` (UI) | `replace_asked`, `file.replace` | A person's ask to fetch one held file again, past Locked and the upgrade margin: its file reads as Incomplete to `media_file::part_incomplete`, its Parts go `missing` and the Title is searched. The file is kept until a new one passes every check. Not Pick Release, and not a replaced file (Live, replaced). |
| Pick (row) | `picked` (UI) | | Organizer rows chosen by click, range or Pick all, which a key or a click then marks together. Not Pick Release. |
| Listed Title | `ListedTitle` | `media_path_id`, `added_at`, `hdr`, `per_hour`, `target` | A Title as `title_list` serves it: its summary, the Media path it is listed under, when its first file arrived, its held files' HDR and size per hour against its Levels' target. |
| Build | `bowerbird_core::build` | `version`, `commit`, `stamp`, `BOWERBIRD_VERSION`, `build::Version` | Which Bowerbird a binary is: its version and the commit it was built from, as `system_info` and `--version` report them. The version is `X.Y.N`, counted by `.github/version.sh`, compiled into the binary's own crate and handed to `build::stamp` first in `main` ([release.md](../release.md)); without one it reads `X.Y.0+unstamped`, and a build off main reads `X.Y.0+branch`. `build::Version` orders versions, dropping either suffix. A binary built without `BOWERBIRD_COMMIT` has commit `unknown`. |

## Auth

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| User | `User`, `UserId`, `Email` | `user`, `user_id`, `email`, `user_add`, `user_list`, `user_set`, `user_remove`, `user_added`, `user_changed`, `user_removed`, `user_name` (what Activity called them: display name, else email; for `user_changed`, before the change) | Someone who signs in, known by their email; no roles. |
| Display name | | `display_name` | What the UI calls a User. |
| Sign-in method | | `auth.oidc`, `auth.password_sign_in` | How people sign in: email and password unless Password sign-in is off, and OIDC when set. A save never turns off the method its own Session was made with. |
| Password sign-in | `AuthSettings::password_sign_in`, `Auth::passwords_on`, `Claims::Ui` `by_oidc`, `Caller::OidcUser`, `WarningKind::PasswordSignIn` | `auth.password_sign_in`, `password_sign_in`, `by_oidc` | Whether a password signs in or may be set. Off only while `auth.oidc` is set. Its Warning is open while OIDC runs and it is on. |
| DNS name | | `auth.public_url` | The address people open Bowerbird at. Settings > Advanced draws it behind a switch. |
| Redirect URL | `SIGN_IN_PAGE` | `/sign-in` | The DNS name plus `/sign-in`: where the OIDC provider sends the browser back, and what a person allows there. |
| Let's Encrypt | `LetsEncrypt`, `Certificates`, `CertificateState`, `CertificateWord`, `ScheduleName::Certificate` | `auth.lets_encrypt`, `certificate` (Schedule and `system_info` field), `auth.lets_encrypt.account`, `auth.lets_encrypt.certificate` | Bowerbird getting and renewing its own certificate for the DNS name, then serving HTTPS on `serve.listen`. `auth.lets_encrypt` is the account email. States: Off, Requesting, Active, Failed. |
| Setup | `SETUP_PATH`, `ANONYMOUS_PATHS` | `/auth/setup`, `/setup` | Creating the first User while none exists: the one write without a sign-in. |
| Credential | `Claims` | `credential`, `aud`, `kind` | A Session or a Token: a JWT under the Signing key plus its `credential` row. |
| Session | `SessionId` | `session` | One sign-in to the UI, for 30 days. |
| Signing key | `SigningKey` | `auth.session_signing_key` | The HMAC key every Session and Token is signed with, a Secret. |
| Token | `Token`, `TokenId` | `token`, `token_id`, `token_list`, `token_remove`, `token_added`, `token_revoked` | An agent's sign-in, made by MCP login, as the User who allowed it. |
| Token value | `TokenValue` | | A presented bearer JWT before it is verified. Never logged. |
| MCP login | `McpLogin`, `Agent`, `authenticate_agent` | `auth.public_url`, `auth.token_lifetime`, `/authorize`, `/auth/consent`, `/auth/token`, `mcp_url` | How an agent gets a Token: MCP's authorization flow, Bowerbird its own authorization server. |

## Cross-cutting

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Event | `Event`, `EventId` | `event`, `event_id`, `name` | Something that happened, on the bus and in the event log. |
| Release chosen, grabbed, placed | `Event::ReleaseChosen`, `ReleaseGrabbed`, `ReleasePlaced` | `release_chosen`, `release_grabbed`, `release_placed` | One Event per Job step from Decide to Place. |
| Tracker failing | `FailingCause`, `WarningKind::IndexerFailing` | `indexer_failing`, `failing`, `failing_cause` | A Tracker that needs a person: refused, or its Adapter out of step with its site or failing on its own. Not a Refusal. |
| Tracker unanswered | `WarningKind::TrackerUnavailable`, `UNANSWERED_FOR`, `OperationError::unanswered`, `engine::unanswered` | `tracker_unavailable`, `unanswered_since` | A Tracker whose Feed polls and searches failed `unavailable` with no failing cause and no Rate limit wait since its last answer. Its row reads Not answering at once; an hour of it raises `tracker_unavailable`. A refused key, a failing cause or any 4xx but 408 and 429 is an answer. |
| Start tries | `bowerbird_core::start::tried`, `START_WAITS` | | An outside call right after a start that gets no answer or an error status, tried again after 5, 10, 20 and 40 seconds before it is a Warning: at a host's start the network comes up a moment after Bowerbird. A refusal or an unreadable answer is not tried again. Compare's start poll, `Watched`'s first call to a source, and the wait for the download client before the first round use it. |
| Release refused | `Event::ReleaseRefused` | `release_refused` | A Refusal. |
| Shadow choice | `Event::ReleaseShadowed`, `Job::shadowed_at`, `JobRecord::shadowed_over`, `JudgedFrom`, `job::JUDGED_NOT_TAKEN` | `release_shadowed`, `shadowed_at`, `replaces`, `shadowed_over`, `judged again: not taken` | In Shadow, the Release a Job would fetch, recorded instead; the Job waits at Fetch. A Release `CompiledProfile::upgrade` counts better than the choice (not an Upgrade: no media file is replaced) becomes a new choice that `replaces` it. Not Pick Release: a person's pick in Shadow is recorded as a Shadow choice too. A new file for each of its Parts ends the wait, "on disk". `shadowed_over` holds the files there at Decide, taken in either mode. A start in Active drops it and the Job searches again. Judged again over its Release and alternatives, asking no Tracker, when its Title's Profile or its Parts' live files differ from what this process last judged it from, and once after each start (`JudgedFrom`, in memory; unlike Judged under, which is stored and Profile only). Still taken for fewer Parts, it lets go of the rest. No longer taken, it ends with `judged again: not taken` and Compare drops it. A pick is not judged again. |
| Download replaced | `Event::DownloadReplaced` | `download_replaced`, `replacement` | A stuck Download removed, its Release refused, and the other Release started (in Shadow, recorded as a Shadow choice instead), in one Event. |
| Part needs help | `Event::PartNeedsHelp` | `part_needs_help` | Logged before #1055, when too many Refusals in a row stopped a Part. No longer logged. |
| Retired word | `Word`, `Word::Retired`, `record::decode_listed` | | A stored word an older build wrote that its enum no longer names, `hdr_loss` or `distance` (#2682): it reads and is served as its raw text, drawn in code. A Comparison's `reason` and a chosen step's `decided_by` are `Word`s. A list read through `decode_listed` leaves out a row it cannot read and logs it by table and id. |
| Event log | | `event_log` | The `event` table: append-only but for Retention (which also re-inserts an older Event without its Described text) and the #1344 spelling rewrite at open. |
| Retention | `retention`, `Retention`, `Pruned`, `RetentionSettings`, `Event::HistoryPruned` | `retention.events`, `retention.jobs`, `history_pruned`, `oldest_at` | Deleting old Events and finished Jobs. [wants.md](wants.md). |
| Schedule | `Schedule`, `ScheduleId`, `ScheduleName`, `Schedules`, `BuiltIn`, `BUILT_IN`, `ScheduleRef` | `schedule`, `schedule_list`, `schedule_set`, `schedule_run`, `schedule_changed` | One of the fixed timed jobs: `feed_poll`, `missing_search`, `library_scan`, `title_refresh`, `retention`, `watch_sync`, `certificate`. [schedules.md](schedules.md). |
| When | `Schedule::when`, `schedule::read_when` | `when` | How often a Schedule runs: a Span of at least `1m`. |
| Span | `Span`, `NotASpan` | `span` | A length of time as people write it, whole-number parts largest first: `1w2d`, `6h`, `90s`. Every setting, Config field and served value that is a length of time is one, and its key names no unit. A page states one as `durationLabel` writes it, `2 h 10 min`. Not a tracing span. |
| Size | `Size`, `NotASize` | | A number of bytes as people write it, in powers of 1,000: `700MB`, `40GB`, `1.5TB`. A served one's key names no unit (settings.md). A measured one (`Size::measured`, `sizeLabel` in the UI) is rounded to three significant digits: `1.37GB`. |
| Rate | `Rate`, `NotARate` | `rate`, `per_hour` | A Size per hour of running time, `1.8GB/h`: what a Level measures. Not a Rate limit, and not a video's bitrate (`Mb/s`). |
| Percent | `Percent`, `NotAPercent` | `percent` | A number with `%`, `10%`: every setting and Config field that is a share. |
| Frequency | `Frequency`, `NotAFrequency` | `frequency` | A count per Span, `6/m`, `1000/d`, `1/2h`: every setting and Config field that is a count per time. Not a Rate. |
| Schedule run | `ScheduleRun`, `ScheduleRunId`, `Outcome`, `Event::ScheduleRan`, `Nudge::Schedule` | `schedule_run`, `schedule_ran`, `running_since`, `outcome` | One run of a Schedule. |
| Run cause | `RunCause`, `RUN_CAUSE_LABEL` | `cause`, `first_tracker`, `watch_sync_on`, `lets_encrypt_on` | What started a Schedule run that neither its time nor a Caller started. Page words: Tracker, Sync on, Let's Encrypt on. |
| Onboarding | `OnboardingState`, `Event::OnboardingSkipped`, `ONBOARDING_PATH`, `onboarding::unfinished`, `stepMark`, `STEP_MARK_WORDS` | `onboarding_get`, `onboarding_skip`, `onboarding_skipped`, `unfinished`, `/start` | After Setup: add Media paths, add a Tracker, Import, set the download client, time the first scan, connect an agent. The Media paths step has no Skip; another step's Skip goes on to the next step, and only the last step's Skip ends it. Unfinished until a Media path exists; skipping is refused before one does. While unfinished, what it has not set up raises no Warning and no Hard error. The step line marks each step Done (its setting is in place; First scan once a Media path was scanned) or Skipped (passed without it, or not set once onboarding was skipped). Done on the last step records no skip. |
| Logged event | `LoggedEvent` | | An Event with its log `id` and `happened_at`. |
| Event bus | `EventBus` | `event_bus` | The in-process broadcast of Logged events, after commit. |
| Sink cursor | `SinkName` | `sink_cursor` | The last Event a Sink is done with. |
| Sink failing | `Event::SinkFailing`, `SinkStatus` | `sink_failing`, `sink_list`, `failing`, `failed_at` | A Sink that could not send. |
| Nudge | `Nudge` | `nudge` | A hint on the bus that something changed without an Event. Never logged. A Nudge a Live stream may have lost becomes a `reload`. |
| Live stream | `LIVE_PATH`, `LiveMessage`, `Hub` (UI) | `/api/v1/live` | The server-sent events the UI reads: Logged events, Nudges and `reload`. |
| Outlets | `Outlets` | | What `serve` runs beside the registry: the Sinks and the Live stream. |
| Jellyfin sink | `JellyfinSink`, `JellyfinSinkId` | `jellyfin_sink` | A Sink that tells Jellyfin which folders changed. Pages call one a Jellyfin server. |
| Watch data | `WatchData`, `WatchHistory`, `watched::store` | `watched`, `sync_watch_data`, `watch_sync`, `unwatched` | What a player last said was watched of a Title: the latest play by any user, and its held Parts played (`WatchData`, served as `watched`). `WatchHistory` is the players' plays one `watch_sync` pass read, before matching to Titles. A Jellyfin sink's or Plex server's `sync_watch_data` lets `watch_sync` read it; with none on, a pass clears it. The Organizer's Watched column shows it. Not `bowerbird_metadata::Watched`, the metadata source wrapper. |
| Jellyfin test | `Jellyfin::reach`, `Reached` | `jellyfin_test` | One call to each Jellyfin sink's `/System/Info` with its key, answered in the Client state's words; `wrong_app`: it answered, but not as Jellyfin. |
| Plex server | `PlexServer`, `PlexServerId`, `Plex` | `plex_server`, `url`, `token` | A Plex Bowerbird reads watch data from; its token a Secret under `plex_server.<id>.`. Pages call one a Plex server. |
| Plex test | `Plex::reach`, `Reached` | `plex_test` | One call to each Plex server's `/` with its token, answered in the Client state's words; `wrong_app`: it answered, but not as Plex. |
| Script | `Script` | `source` | The Rhai code in an Adapter's `source`. |
| Script host | `ScriptHost`, `ScriptLimits` | `script_host` | Compiles Scripts and runs them under limits. |
| Host function | `host_functions`, `HOST_FUNCTIONS` | | A Rust function the Script host hands to Scripts: their only way to reach outside. |
| Entry function | `ScriptFunction` | `function` | The Script function a caller names. |
| Settings | `Settings` | `settings` | How the process runs: `settings.yaml`, the environment, which wins over it, and `--log-level`, which wins over both. Not the UI's Settings. |
| Settings section | `SettingsSection`, `<Area>Settings` | | Part of the Settings under its own top-level key. |
| Matching settings | `MatchingSettings` | `matching` | The switches of the safety nets that refuse a wrong Release or file, each on by default; Settings > Advanced lists them. Primary matching (the Tracker's id, the name, the year) has none; with `matching.refuse_unrelated_name` off an agreeing id skips the name. Not the Match or the Matcher. |
| State folder | `Folders::state` | `/state`, `--state-folder` | The database, `config/`, `settings.yaml` and `bowerbird.lock`. |
| State lock | `StateLock` | `bowerbird.lock` | An exclusive system lock on a file in the State folder, taken by `serve` before it touches anything there. A second `serve` on the folder ends at once. The system drops it when the process ends. `bowerbird secret` does not take it. |
| Secret | `Secrets`, `SecretName`, `Plaintext`, `Event::SecretSaved`, `Event::SecretRemoved` | `secrets`, `secret_list`, `secret_remove`, `secret_saved`, `secret_removed`, `<name>.sealed`, `bowerbird secret` | A value sealed at rest, one `.sealed` file each; a field holds its name or, left empty, uses the one under its own key. The relay holds its own `Plaintext` copy: it links no `bowerbird-secrets`. |
| Secrets key | `KEY_FILE` | `/key/key`, `--key-folder` | The AES-256 key that seals and opens every Secret. |
| Secret input | | `writeOnly` | An Operation input sent, never answered back. |
| URL field | `url_field::check` | `url`, `qbittorrent.url`, `auth.public_url`, `auth.oidc.issuer` | An address held in Config or settings: http or https, no userinfo, query or fragment. |
| Effective settings | `Effective` | | The Settings after every section is claimed. |
| Origin | `Origin`, `Settings::set_by_flag`; UI `originMark`, `StateMarks` | `origin`, `origins` | Where a setting's value came from: default, file, environment or flag. A form shows it as a state word beside the key: Default, File, or Pinned for environment and flag; a Config item's key it leaves out reads Default. Restarts is the other state word. A row shows one `?` after its state words. |
| Pinned | `Field::pinned`, `Effective::pinned`, `SettingsSection::PINNED`; UI `PinnedText` | `pinned` | A setting the environment or a flag sets: no save changes it. Not the Title's Locked. |
| Saved settings | `SavedSettings`, `SETTINGS_FILE`, `Event::SettingsSaved`, `Exit::Restart` | `settings_get`, `settings_save`, `settings.yaml`, `settings_saved`, `restarting` | Settings, Config and Secrets changed through `settings_save`. |
| Restart hold | `RESTART_HOLD`, `Nudge::Restarting`, `SavedSettings::restart_in` | `restart_in`, `restarting` (Nudge), `started_at` (`system_info`) | The 3 seconds between a save that needs a restart and the restart, counted down on every open page. |
| Restart line | `RestartWatch`, `useRestartLine`, `restarted` (UI) | | The line under the header on every open page: the restart countdown, "Connecting…", "Offline" and "Back online". |
| Unknown key | `Effective::unknown`, `drop_unknown` | | A key in a file no Field names: warned of and dropped. |
| Live section | `Live`, `Settings::section` | | A Settings section's value in force. A save publishes it unless it changes a Restart key. A section's counterpart to Kind receiver. |
| Restart key | `SettingsSection::RESTART`, `Field::restarts` | `restarts` | A setting that only a restart of `serve` applies, with why. |
| Field | `Field`, `Shape`, `fields_of` | `fields`, `shape`, `pinned`, `restarts`, `description`, `example`, `x-order` | One key of a settings section or Config kind as an input sees it. |
| Draft | `DraftProvider`, `useDraft`, `ui/src/draft.ts` (UI) | | A Settings subpage's, or one list item's form's, unsaved edits. |
| Notice | `say`, `sayDone`, `Notice`, `ui/src/notice.tsx`, `TestButton` (UI) | | A sign that an action worked: a word (Saved, Added, Canceled, Removed, Tested, Checked, Skipped, Scanned), and the name of what it touched, a Title as a link, then a Test's or Check's answer, drawn once in the app's frame so it outlives a page change. Not a page's own `.notice` line (Account), nor TMDB's attribution notice. |
| Item form | `Dialog`, `DraftDialog`, `FormPage`, `DraftPage` (UI) | `/settings/trackers/<id>` | What a list's Add and Edit open: a dialog for a few fields, or a page for a thing with sections; never a form on the list. |
| Modal | `Modal`, `ui/src/modal.tsx` (UI) | | The one shell over the page that every dialog opens in; it holds the keyboard until it closes. |
| Confirm | `Confirm`, `useConfirm`, `KEEP_LABEL` (UI) | | The question a destructive action asks in place: the action, then Keep. |
| Panel | `useFocusBack`, `ui/src/panel.ts`, `PickPanel`, `TitleSearch`, `ScopeEditor`, `RuleForm` (UI) | | What a button opens in the page, under it or in its place, not over it. Closing it gives focus back to its opener. Not a Modal. |
| Store | `Store` | `store` | The one SQLite file holding state and the event log. |
| Tables | `Tables`, `TABLES`, `Tables::at_open` | `tables.sql` | One area's `CREATE ... IF NOT EXISTS` statements, run at every open. `at_open` then rewrites what an older build stored, in the same transaction. |
| Document | | `body` | A table whose row is an id, a few fixed columns and `body`, its Record as JSON. |
| Record | `record::encode`, `record::decode`, `ScheduleRecord`, `UserRecord`, `RateLimitRecord`, `JobRecord`, `StepRecord`, `CollectedRecord`, `MatchAttemptRecord`, `FeedRecord`, `TitleRecord`, `PartRecord`, `WantRecord`, `WarningRecord`, `SignInHoldRecord`, `CompareRecord` | | The struct a Document's `body` holds. |
| Config | `Config` | `config` | The declarative files agents manage through `settings_save`. Crate `bowerbird-config`. |
| Config kind | `ConfigKind`, `KindItems` | `kind` | One sort of Config item, e.g. `library`. Not a media Kind. |
| Config item | `Item`, `ConfigItemId`; UI `ItemTrouble` | `item`, `id` | One file in a Config kind's folder; its id is the file name. One the running process leaves out reads Ignored, or Not valid YAML; not an Ignored path. |
| Kind receiver | `KindReceiver` | | A kind's valid items, replaced on every save that touches it. |
| Plan, apply | `Commit` | `plan`, `applied` | A dry run that answers what a change would do, then the change. |
| Config change | `Change`, `Written`, `ConfigChange`, `changed_fields`, `ChangedValue`, `changed_values` | `config`, `changes`, `config_applied`, `changed`, `values` | An item to create, replace or delete; what was written; the record in `config_applied`. `changed`: the dotted fields an update changed, not a `change`. `values`: each with its value before and after, a Secret field's left null; `settings_saved` carries them too. |
| Save items | `SaveItems`, `InSave` | | A save's items as a kind's check sees them, before they are written. |
| Config action | `ConfigAction` | `action` | `create`, `update`, `delete` or `reset`. A first save over a built-in item is `update`, and deleting that item is `reset`: the built-in is back. |
| Item origin | `ItemOrigin`, `with_origins` | `origin`: `builtin`, `added`, `replaces_builtin` | Whether a Profile is shipped, a Config item with a new id, or a Config item in place of the built-in of its id. Not a setting's Origin. |
| Adapter origin | `AdapterOrigin`; UI `ADAPTER_ORIGIN_WORDS` | `origin`: `builtin`, `added` | Whether an Adapter is shipped or a Config item. A built-in is never replaced in place (#1815). |
| Validation error | `ValidationError`, `ItemError`, `SaveFieldError` | `errors`, `field` | Why an item is refused, naming the field. |
| Observability | `Observability`, `ObservabilitySettings` | `observability` | Logs and metrics. |
| Log level | `LogLevel` | `log_level`, `--log-level` | The lowest level of Bowerbird's own lines written: `debug`, `info`, `warn`, `error` or `fatal`. Not a Profile's Level. |
| Gauges | `SetGauges`, `ScrapeRecorder`, `<area>::gauges::set` | `/metrics` | Metrics read from the store or memory at each scrape. [metrics.md](../metrics.md). |
| Metrics switch | `ObservabilitySettings::metrics` | `observability.metrics` | Whether `/metrics` serves; off, it answers 404. |
| Stats page | `Stats`, `Collected` (UI) | `/settings/stats` | Graphs of `/metrics`, polled while the page is open and kept in memory only. A graph before its second poll reads Waiting. |
| Health probe | | `/livez`, `/health` | Unauthenticated liveness and store checks. |
| Memory cache | `MemoryCache` | `memory_cache` | Values kept in the process, lost at a restart. |
| File cache | `FileCache`, `bowerbird_relay::cache::FileCache`, `past_the_cache`, `is_past_the_cache` | `file_cache` | Responses fetched from outside, kept on disk by URL with expiry. A Metadata source call inside `past_the_cache` asks the service and caches its answer. The relay keeps its own answers in one, which it never shares with Bowerbird's. |
| Caches | `Caches` | `cache_stats`, `cache_clear` | Every Memory cache and File cache, by name. |
| Cache usage, cache kind | `CacheUsage`, `CacheKind` | `caches[]`, `kind` | One cache's row in `cache_stats`; `memory` or `file`. Not a media Kind. |
| HTTP client | `HttpClient` | `http` | The one outbound client. Not a Download client. |
| Rate limit | `RateLimit`, `RateLimitKey`, `bowerbird_relay::limit::RateLimit` | `rate_limit`, `calls`, `burst` | How often Bowerbird may call one service. The relay keeps three per upstream: calls, searches and builds. |
| Proxy | `Site::proxy`, `HttpClient::through` | `site.proxy` | An HTTP proxy one Tracker's calls all go through, `http://host:port`. Only a Tracker names one; no client reads the proxy environment variables. |
| Fixture | `bowerbird_http::testing::scrub`, `SCRUB_RULES` | | A response from an outside service saved for tests: recorded, written by hand in its shape, or synthetic, as the README beside it says. A recorded one goes through the scrubber first. A built-in Adapter's are also its Adapter fixtures. |
| Key scan | `bowerbird_http::key_runs`, `KeyRun` | | Finds runs of 16 or more letters and digits, at least one of each, outside a query value named plain and other than a 40-digit hex info hash: what a key looks like. Says where and how long, never the value. |
| Client category | | `qbittorrent.category` | The label the download client files Bowerbird's Downloads under. Not a Category. |
| Path mapping | `PathMapping`, `map_prefix` | `path_mappings`, `local` | A prefix swap between Bowerbird's paths and an outside service's. |

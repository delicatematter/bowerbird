# Vocabulary

One name per concept. Use these spellings in types, modules, operations, tables, settings and docs. A new concept gets a row in the PR that introduces it; an existing concept never gets a second name.

Columns: the term as prose uses it, the Rust type, and the `snake_case` form for tables, columns, JSON fields, operation names and settings keys. A blank cell means the obvious form (`Want`, `want`).

## Model

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Id | `WantId`, `bowerbird_core::id` | `id`, `<entity>_id` | What names a stored thing: `<entity>_<17 letters and digits>`, e.g. `want_h9F30sfGp2yTnMpq0`, sorting by creation. Prefixes: `want`, `title`, `part`, `media_file`, `job`, `step_result`, `refusal`, `event`, `user`, `token`, `session`, `warning`, `schedule`, `schedule_run`. Things defined in config are named by their file instead. |
| Want | `Want`, `WantId` | `want`, `want_id` | A request for what a Title is missing, with a Scope; it reads its Profile from the Title, and the Placement script picks where its files go. `want_get` returns it with its Parts. `want_set` changes the Title's Profile through it, in effect at once (a collecting Job is judged again, missing Parts are searched); for a fulfilled Want it sets the Title's (`title_changed`). `want_changed` carries `change`, which says what changed and what it did in a few words (`profile p → q · choosing at …`, `live`, `shadowed`, `needs a pick`, `asked again`). |
| Follow | `Title::follow` | `follow` | A show whose newly announced episodes get a Want on their own, with the Title's Profile. Set by `want_add` from the Scope's `future`, or `title_set` (Event `title_changed`); a cancel turns it off. |
| Held | `TitleSummary::held`, `want::IN_LIBRARY` | `held` | A Title with at least one live media file (not replaced, not gone): what the Library is (#340). A Title wanted with nothing on disk is a Want only; a show with some episodes held is in the Library and its missing ones are on Wants. A Title whose last file goes is no longer Held: a `file_gone` Warning asks whether to want it again. `title_list`, the Library page and `bowerbird_library_titles` count Held Titles. |
| Removed | `Title::removed` | `removed`, `removed_at`, `title_remove`, `title_removed` | A Title taken out of the Library: hidden from lists and not adopted again by a scan. Its files stay unless `engine.delete_removed_files` (default off); `title_remove` with `plan` says which before anything happens. Asking for it again brings it back. |
| Title | `Title`, `TitleId`, `TitleSummary` | `title`, `title_id`, `title_list`, `title_get` | The film or show a Want points at, or one a Library scan adopted without a Want. `TitleSummary` is a Title in `title_list`, with its Parts out and not `skipped` (`parts_out`, whether a Want covers them or they are in the Library), of those the `available` ones (`parts_available`), those not out yet (`parts_unreleased`), those in `needs_help` (`parts_needs_help`), whether it has a Want (`want_count`, 0 or 1), whether it is Held (`held`) and its Download progress (`downloads`). `title_list` sorts by name with a leading The, A or An aside, and lists only Held Titles unless asked otherwise (`held`: `true` by default, `false` for those not Held, `null` for both). Its filters combine: `name` (contains), `kinds`, `tags` (every one), `root_id` (a live file there) and `min_resolution` (every live file at least that); the Library page keeps them in its address. `want_list` takes `name` too. `metadata_at` is when the Metadata source last filled it in, by match or refresh; not the Want's `matched_at`, which is set once. |
| Poster | `Title::poster`, `TitleMetadata::poster` | `poster`, `tmdb.image_url` | An image URL for a Title from the metadata source, set at match and refresh, on the image host `tmdb.image_url` names for TMDB, TheTVDB's for Skyhook, and TMDB's own for Radarr's metadata service. The TMDB Stub draws one per catalogue entry. |
| Warning | `Warning`, `WarningId`, `WarningKind`, `WarningAnswer` | `warning`, `warning_list`, `warning_get`, `warning_answer`, `warning_raised`, `warning_answered`, `warning_closed` | Something a person should decide on, open until answered; work carries on meanwhile. `warning_list` reads a Page of open ones, or one Want's with `want_id`, oldest first or `newest_first`. `still_wanted`: a Want found nothing for `wants.ask_after_days` (default 180) after its Parts came out; answer `keep` (ask again after the same time) or `cancel`. `file_gone`: a Library file is gone from disk; answer `want` (its Parts wanted again, by the Title's Want or a new one with the Title's Profile or `profile_id`) or `remove` (Removed, unless other files of it are on disk). `videos_beside`: a placed film's folder holds other videos that may be films, which only a person deletes; answer `keep`, which only closes it. `scan_refused`: see Scan refusal. `metadata_unavailable`: a Metadata source refused or is down (`Warning.metadata_source` names it); it takes no answer and closes on the source's next answer. `indexer_failing`: see Indexer failing; it takes no answer. `parts_unlisted`: a refresh found episodes held on disk that the Metadata source no longer lists, as after switching sources; their files stay; answer `keep`, after which refreshes stop asking about those Parts. `warning_closed`: closed unanswered because it settled itself, as a gone file coming back, a `still_wanted` whose Parts are no longer waiting, or any Warning of a Want that went. |
| Dismissed | `Dismissal`, `Warning::dismissed` | `dismissed`, `dismissed_by`, `dismissed_at`, `warning_dismiss`, `warning_dismissed` | A Warning hidden from the top of the Library by `warning_dismiss`, with who and when; not an answer: it stays open, listed and answerable, and `warning_list` filters on it with `dismissed`. Raised again, it shows again: another Warning of its kind about the same Title or Root, or a raiser that finds it open with its condition back (`videos_beside`). A raiser that keeps the open one as it is (`still_wanted`, `scan_refused` with the same cause) leaves the dismissal. |
| Tag | `Tag`, `TagOrigin`, `TitleTag`, `Title::tags` | `tag`, `tags`, `title_tag`, `origin`, `tag_list`, `tag_add`, `tag_remove`, `tag_added`, `tag_removed` | A plain lowercase word about a Title (`standup`, `drama`, `japanese`, `1990s`), words joined by `-`. Its origin is `classifier`, or `added`/`removed` by a person or agent; those two outlast every refresh. Tag origin is not a setting's Origin. `Title::tags` holds the Classifier's and the added ones, not the removed. |
| Classifier | `bowerbird_core::tag::classify`, `TitleFacts` | `facts` | What fills a Title's Tags when it is first known and at match and refresh: Kind (`film`, `show`, `anime`, `daily`; the script's `kind` spells them `show` and `daily_show`), decade, and from the metadata's `TitleFacts` its genres, studios or networks, original language, countries, plus `standup`, `documentary`, `animation` and `kids` where genres or keywords say so, and one Tag of a show's Show type (a `documentary` genre and Show type give the same Tag). |
| Alias | `Title::aliases`, `TitleMetadata::aliases` | `aliases` | Another name a Title is known by: the metadata source's original and alternative titles in Latin script, set at match and refresh. `TitleMetadata::original_name` holds the original-language one when it differs from the name. A Release under any of them is the Title's. |
| Part | `Part`, `PartId` | `part`, `part_id` | One thing to acquire: the film itself, or one episode, named (`name`) when the metadata names it. |
| Kind | `Kind` | `kind` | What sort of media a Title is; supplies metadata source, parsing, numbering and naming. |
| Season | `PartGroup` | `season`, `seasons` | A number on a Part of a show; `0` holds specials. A Parsed release names several for a multi-season pack. `PartGroup` is one season's Parts in `want_get` and `title_get` (`seasons[]`); a film's one group has no season. |
| Number | | `number`, `numbers` | A Part's place within its season (`Part::number`, the `05` of `S02E05`). A Parsed release lists one per Part it holds. A seasonless show Part holds its Absolute number here until a match gives it a season. |
| Part number | `PartNumber` | `{season, number}` | Where a Part of a show sits, e.g. S01E04. How a Selection names a Part, so it can be chosen before the Parts exist. |
| Scope | `Scope` | `scope` | Which Parts of a Title a Want covers: a Selection, `future` and `specials`. Default `"all"`, future on, specials off. Parts outside are `skipped`. |
| Selection | `Selection` | `selection` | The Parts known now that a Scope takes: `"all"`, or chosen seasons and Part numbers combined. A chosen season also takes its later Parts. |
| Future | `Scope::future` | `future` | Whether Parts announced later join a Scope. An empty Selection with future on is "future only". |
| Specials | `Scope::specials` | `specials` | Whether season 0 joins `"all"` and `future`. A chosen season 0 or special is in regardless. |
| Announced | `Announced` | | When a Part became known: `Before` (at match or the last re-scope; the Selection decides) or `Later` (future decides). |
| Re-scope | `Rescoped`, `PartChange` | `want_rescope`, `want_rescoped`, `unskipped`, `skipped`, `plan`, `applied` | Set a Want's Scope: Parts move between `skipped` and their real state; media files, Jobs and history stay. Plan, apply in one operation: `plan: true` returns the moves and changes nothing. |
| Profile | `Profile`, `ProfileId` | `profile`, `profile_id`, `warnings` | Named quality preferences: Levels best first, `choose_after_hours`, `tolerance_percent`, an optional `except` and an optional `description` in words, e.g. `4k-preferred`, set on a Title (`title_set`) and used by its Want and upgrades. Defined in config or built in; the old form with `tiers` and a `cutoff` is refused with a message on how to write Levels. `want_add` without one uses `wants.default_profile` (default `any`), which `profile_list` names (`default_profile_id`); an Import's is the one its step picks, by default the same. `profile_check`'s `warnings` name a Level an earlier one makes unreachable; they are advisory text, not a Warning. [choosing.md](choosing.md). |
| Level | `Level`, `LevelResolution`, `Fit`, `Level::takes_largest` | `levels[]`, `level`, `largest` | One rung of a Profile, first is best: a `resolution` (`2160p`, `1080p`, `720p`, `sd`, `any`) and a size range in GB per hour of running time (`min_gb_per_hour`, `max_gb_per_hour`, half and double the target when left out) around a `target_gb_per_hour`. A release meets it when it has that resolution and its size is in range; it meets the first it can, and a `Fit` says which, whether on target and how far from it. Shown and sent 1-based (`level 1, 2160p`); `Fit::level` and `collected_release.level` count from 0. A target past the max (`Level::takes_largest`, built-in `any`) makes the closest the largest: `profile_list` marks it `two_hours.largest`, and people read "the largest on offer", not the target. Only a Profile's Level; not the "nested level" of Unpack or a "top-level key". |
| On target | `Fit::on_target` | `on_target` | A release or file whose size is within the Profile's `tolerance_percent` (default 10) of its Level's `target_gb_per_hour`; everything on target is equally good, and a file on target is never replaced within its Level. A Level without a target has none. |
| Choose after hours | `CompiledProfile::choose_after_seconds` | `choose_after_hours` | On a Profile: how long, from the publish time of the first better release, Bowerbird collects releases before it chooses. Default 1; `0` takes the first that meets a Level, and a release published long ago is chosen at once. |
| Collecting (shown as Choosing) | `Job::choose_at`, `job::Collected`, `Want::collecting`, `Collecting`, `CollectedRelease` | `collecting`, `choose_at`, `collected_release`, `collected`, `indexers`, `bytes_per_hour` | A Job that found something better than what is held and waits for `choose_at` to choose. It searches no more; the Feed hands it what else appears for its Parts. What it keeps is in `collected_release`, at most 100 per Part, emptied when it chooses or ends. `want_get` and `want_list` say what it has seen (`collected`: one row per Release name in the order the Job ranks them, the best first, with its Indexers, Quality, size per hour, publish time, Level and whether on target) and when it chooses; its `collect` step result says the same in the Job's story. |
| Running time | `Running`, `PartMetadata::running_minutes`, `Measured` | `running_minutes`, `running` | A Part's length in minutes from the metadata source, stored on the Part (`part.running_minutes`); sizes are measured per hour of it. A pack's is the sum of its episodes'. Unknown, a film counts as 120 minutes and an episode as 45, and the reason says it was assumed. |
| Except | `Profile::except` | `except` | A Profile's script condition over `quality`: a release it matches is refused at every Level. For odd cases (no Dolby Vision, a codec); size units `KB` … `TiB` are in scope, and `22GB` reads as `22 * GB`. An error refuses nothing, logged once. |
| Tolerance percent | `Profile::tolerance_percent` | `tolerance_percent` | On a Profile: how far from `target_gb_per_hour` still counts as On target. Default 10. |
| Library | `Library`, `LibraryId` | `library` | The one catalogue of everything Bowerbird holds (invariant 1), and its Config item `config/library/library.yaml`: its Roots, `default_root`, Placement script, Naming scheme, `max_gone_percent`, `auto_import` (adopt new files, default on), and the Adopted Profile. Nobody chooses a Library: an item under another id is refused at load and plan (`ConfigKind::refuse_id`). The Titles it holds are the Held ones. |
| Adopted Profile | `Library::adopted_profile`, `Library::adopted_follow` | `adopted_profile`, `adopted_follow`, `profiled` | The Profile each scan gives a Title the Library holds that has none and is not Never upgrade, and whether such a show follows. Default none: never upgraded. `library_scanned` counts them (`profiled`). |
| Never upgrade | `Title::never_upgrade` | `never_upgrade` | A Title with no Profile on purpose, so the Adopted Profile passes it by. Set and cleared by `title_set`, set by an Import for what Radarr or Sonarr hold unmonitored; any Profile given clears it. |
| Root | `Root`, `RootId` | `roots`, `root_id`, `default_root` | A place on disk the Library spans: an absolute `path` and its `storage`. Holds any Kind. One is the default. |
| Placement script | `PlacementScript`, `RootChoice` | `placement_script`, `placement_explain` | The Library's Rhai switch over a Title's `tags`, `kind`, `year` and `title` that names the Root its files go to. Nothing named means the default Root; a failure or an unknown Root also means the default, with a warning and Event `placement_defaulted`. A Title with files already in a Root stays there (`RootChoice.already_there`). `placement_explain` says which Root and why (`RootChoice`). |
| Media file | `MediaFile`, `MediaFileId` | `media_file`, `media_file_id` | A file in a Root that stores a Part. |
| Piece | `Piece`, `Pieces`, `Joined` | `piece`, `joined` | One file of a film stored in several (`cd1`, `cd2`, `part1`): each is a media file of the one Part, numbered in `piece`; Decide weighs them as one file (`media_file::on_disk`), and an upgrade retires the joined ones. Joined only when certain, and `joined` says why: `disc` (a disc number, no two pieces feature length) or `length` (`part`/`pt`, every piece read under 45 minutes). A piece without it is never deleted: an upgrade drops its row and leaves the file; a scan splits a join it no longer finds certain (`media_file::split`). |
| Indexer | `Indexer`, `IndexerId` | `indexer`, `indexer_id` | A source that answers a query with Releases, and usually has a Feed. Defined in config; its optional `priority` (lower first) ranks its Releases among equals. |
| Release | `Release` | `release` | One offering found by an Indexer; may contain several Parts. |
| Rank | `Rank` | `decided_by` | How Decide orders acceptable Releases, best first: Parts held, Level, on target, closest to the target, the larger at equal distance, Revision, seeders by order of magnitude, the Indexer's `priority`, the Release id. Only a higher Level, or on target where the file is not, makes an upgrade. |
| Release id | `ReleaseId`, `ReleaseId::with_site_id` | `release_id` | A Release's stable id, `release_<17 letters and digits>`, hashed from the Indexer's name, the Release's file name and, when the site gives one, its Site id (rule C): the same Release has it wherever it is seen (Search results, Jobs, Refusals, Events). |
| Download | | `download` | A Release grabbed and handed to a download client; the client names it by its Client download id. |
| Job | `Job`, `JobId`, `JobSummary` | `job`, `job_id` | One attempt to get Parts through the stages: those it searches for, then every Part its Release holds (`job_part`). `JobSummary` is a Job in `job_list`, with its Title and its Parts' `part_numbers`. |
| Take by hand | `Engine::take` | `release_name` on `want_search`, `job.take` | A person names one Release for a Want: a Job searches for it and judges it alone, and a season pack is taken even for one missing episode. Everything after Decide is the usual path. |
| Fold | `Job::searches` | `searches` | A Job that ends `failed` with nothing ever chosen, for the same Parts as the Job before it which ended the same way, takes that Job's place: `searches` adds up, `started_at` is the first search, `updated_at` the last, and only the latest search's step results stay. |
| Searched at | `Want::searched_at`, `want::set_searched` | `part.searched_at`, `searched_at` | When a Job last searched for a Part, or judged what a Feed offered for it. A Want's `searched_at` is its Parts' latest; `want_list` and `want_get` give it. |
| Comb due at | `Want::comb_due_at` | `comb_due_at` | The earliest the comb searches a missing Part again. Not `search_due_at`, the worker's pacing, which also applies the Feed fallback and Gap catch-up. |
| Step | | `step` | One plugin invocation within a Stage. |
| Step result | `StepResult`, `StepResultId` | `step_result` | The recorded outcome and reason of one Step in a Job. |
| Step detail | `StepDetail`, `RuledOut`, `DecidedBy`, `JobRefusal` | `detail`, `searched`, `judged`, `chosen`, `collecting`, `missed`, `needs_help`, `ruled_out`, `decided_by`, `refusals`, `running_assumed`, `largest` | The typed facts of a Search or Decide step result: what an Indexer or Feed returned; each Release's Indexer, Level, whether on target, size per hour, Parts held, Revision and why it was ruled out (`no_level`; `one_missing`: a season pack for one missing episode); whether its size per hour is over an assumed running time (`running_assumed`); the chosen Release's Level, whether that Level takes the largest (`largest`), and the first rung of the Rank that set it above the next best (`only`, `parts`, `level`, `on_target`, `distance`, `size`, `revision`, `seeders`, `indexer`, `tie`); a Job collecting, what it has and when it chooses. A Decide that took nothing records a Missed; a Part gone `needs_help` names the Releases refused (`release_names`). Reasons count distinct Releases: one two Indexers offered is one. `job_list` gives each Job its `refusals` (see Refusal), last changed first. |
| Missed | `Missed`, `MissCause`, `BestMissed`, `Want::missed` | `missed`, `causes`, `best`, `lacked`, `unsearched` | What a Decide that took nothing saw: how many distinct Releases, grouped by why they were ruled out (and which Rule), and the best that missed with its Quality. When the best met no Level, `lacked` says why in words with the numbers for the Title (`66.0 GB, 33.0 GB/h, max 28.0 GB/h`, `no level for 720p`, `refused by this Profile's except`). The failed `choose` step's detail; `want_list` and `want_get` read it from each missing Part's latest Job rather than store it again. |

## Kinds

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Film | `Kind::Film` | `film` | A Title that is one Part. |
| Daily show | `Kind::DailyShow` | `daily_show` | A show with episodes numbered by air date. |
| Anime | `Kind::Anime` | `anime` | A show with episodes numbered absolutely. |
| Show | `Kind::Show`, `Kind::is_show` | `show` | Any Title but a film; in code it is a `Title`, and `Kind::is_show` tells which. As a Kind, `show` is the one with episodes numbered by season and number, so `Kind::Show` is one kind of show among daily shows and anime; `series`, Sonarr's word, is refused with an error naming `show`. |
| Episode | | `episode` | Prose for a Part of a show; in code it is a `Part`. |

## Want lifecycle

A Want has no state column: it exists while something it asked for is missing.

| Step | Meaning |
|---|---|
| Ask | `want_add`, Event `want_added`; asking for a Title that has a Want changes it (`want_changed`): one Want per Title. Sets the Title's Profile and Follow, and brings back a Removed Title. |
| Matched | `Want::matched`: a Metadata source confirmed the Title and added its Parts. Until then the Want only waits for a match. |
| Needs a pick | `Title::needs_pick` (`needs_pick`): unmatched because its name fits several of the Metadata source's Titles and no year or id narrows them; a Want shows it on its Title. `want_match` with a `tmdb_id`, `tvdb_id` or `imdb_id` resolves it, or `title_refresh` with one for a Title a scan adopted. |
| Progress | `WantProgress` (`progress`): its Parts in scope by state, counted at read; `choosing` and `queued` split out of `searching` and `downloading`. |
| State | `WantState` (`state`): the one word a Want reads as, computed at read; see Want states. |
| Last Profile | table `last_profile`, `title_lookup`'s `last_profile_id`: the Profile of the Want each caller added last, preselected when adding. |
| Fulfilled | Every Part in scope `available`: the Want is deleted and Event `want_fulfilled` keeps it, with its Parts. Upgrades carry on from the Title's Profile. |
| Cancel | `want_cancel`, Event `want_cancelled`: the Want is deleted and the show stops being followed; a running Job stops and its Download is removed. Library files stay. |

**Match** (operation `want_match`, Event `want_matched`): a Metadata source filling in an unmatched Want's Title and adding its Parts. Not the Matcher, which assigns files to Parts. A Title a scan adopted has no Want and is matched the same way (`bowerbird_metadata::find`, `want::match_adopted`, Event `title_changed`): by the worker unasked, oldest first under its own Call budget, or by `title_refresh` with its `title_id`. `match_attempt_list` counts those still waiting (`adopted_waiting`, of them `adopted_needs_pick`) and every Title in the Library with metadata and no Want (`library_matched`), a fulfilled Want's included; so does `bowerbird_adopted_titles`.

**Call budget** (`CallBudget`, setting `engine.adopted_calls_per_minute`): the metadata source requests a minute the worker spends matching adopted Titles, counted per request (`bowerbird_metadata::calls`), not per Title.

**Lookup** (operation `title_lookup`, `MetadataSource::lookup`): fetching one Title with its Parts from the Metadata source, storing nothing, with the Tags the Classifier would give it, the Root the Placement script would choose and a Kind its Show type suggests: the preview before Ask. Search (`title_search`, which the UI's search bar asks) finds candidates by name; lookup reads one by id.

**Known** (`Known`, `want::KnownTitle`, field `known` of `title_search` and `title_lookup`): a candidate that is already a Title, with its Want if it has one and whether it is Held (`held`). A Removed Title is not known. `title_search` returns each candidate as `Found {title, known}`.

**Local search** (`title_search` with `local: true`, crate `bowerbird-metadata`, module `local`): what Bowerbird already knows by a name, without asking the Metadata source: every Title row and the Searched cache, ranked by `title::comparable` (whole name, start, start of a later word), each title once, `kind` optional. The Search bar asks it at every key. The **Searched cache** (Memory cache `searched_titles`) holds the Metadata source's search answers for it.

**Match attempt** (`MatchAttempt`, table `match_attempt`, operation `match_attempt_list`): the last failed try to match a Title, by the worker or `title_refresh`, a pending Want's or one a scan adopted, with the reason, the candidates for an agent or person to pick from, and for an adopted Title one of its files (`file`, `AttemptFile`). `needs_pick: true` lists only adopted Titles waiting for a pick, a page at a time; the On disk page shows those. `not_found` marks an attempt where the source answered and nothing fits ('Details not found' on the Title and On disk pages), as against a call that failed, which the worker retries soon; `not_found: true` lists only adopted Titles with such an attempt, `title_id` only one Title's.

**Refresh** (operation `title_refresh`, `want::refresh_title`): asking the Metadata source again for a matched Title, adding Parts announced since and updating changed release dates. The Want's Scope decides whether new Parts are wanted, or Follow when there is no Want; existing Parts keep their state. `title_id` picks one Title; without it every followed show is refreshed. For a Title a scan adopted that has no metadata yet (`title.metadata_at` unset), it matches instead, as the worker does (`bowerbird_metadata::find`); `tmdb_id`, `tvdb_id` or `imdb_id` picks when its name fits several. A Part the source no longer lists stays; held on disk, it is named in a `parts_unlisted` Warning (`unlisted`). The `title_refresh` Schedule refreshes each matched show at each run, an ended one at most weekly.

## Want states

Rust `WantState`, field `state` of a Want, `TitleSummary::want_state` and `Known::want_state`. The first that holds, in this order; a show reads as its most urgent Part and adds its counts by state. A Part's or Job's word in the UI comes from the same list: a running Job shows its Stage's (`decide` reads Choosing, `place` and `announce` Processing).

| State | snake_case | When |
|---|---|---|
| Needs a pick | `needs_pick` | Its name fits several Titles. |
| Not matched | `not_matched` | No Metadata source has confirmed it yet. |
| Needs help | `needs_help` | A Part is `needs_help`. |
| Downloading | `downloading` | A Part is downloading. |
| Queued | `queued` | Every downloading Part's Download is queued. |
| Processing | `processing` | A Part is processing. |
| Choosing | `choosing` | A Job is collecting for a Part (`choose_at` set). |
| Searching | `searching` | A Part is searching. |
| Missing | `missing` | A Part is missing. |
| Not out yet | `unreleased` | A Part is not out yet, or it has none. |
| In library | `available` | Every Part is in the Library. |

## Part states

Rust `PartState`, column `state`.

| State | Meaning |
|---|---|
| `unreleased` | Not out yet. |
| `missing` | Out, wanted, no file. |
| `searching` | Asking Indexers. |
| `downloading` | Release grabbed, in the download client. |
| `processing` | Unpack, verify, match, place. |
| `available` | In the Library. |
| `needs_help` | A Processor, naming or the Placer failed, or `engine.max_failures` Releases in a row were refused for it. Not searched until `refusal_clear`. |
| `skipped` | Outside the Want's Scope. A running Job is cancelled at its next Step boundary once every Part it holds is skipped; otherwise the skipped Part is not placed. |

**Out** (`ReleaseDates::is_out`, `out_day`): a Part is out once Releases can exist: at its digital or physical date, the day after its air date (UTC), or 90 days after cinema when none is known. Out decides `missing` over `unreleased`, and a Release holding a Part not out is not taken. Dates schedule no search.

## Job states

Rust `JobState`, column `state`.

| State | Meaning |
|---|---|
| `running` | Not done; the worker picks it up, also after a restart. |
| `succeeded` | Every Part it holds that is still wanted is in the Library. |
| `failed` | Ended without some of its Parts; the last step result says which and why. |
| `shadowed` | Stopped after Decide in shadow mode; nothing grabbed. `release_name` is the Release it would have grabbed. |
| `cancelled` | Stopped at a Step boundary: no Part it holds is wanted any more. |

**Job outcome words**: the one word a page shows for a Job (`words.ts`, `jobWord`), from the Want states so a Job and its Want never disagree. `job_list`'s `needs_help` says whether it left a Part `needs_help`: how the Job ended, so it stays after the Part is searched again.

| Job | Word |
|---|---|
| `running` | Its Stage's Want state: Searching, Choosing, Downloading (Queued while its Download waits), Processing |
| `succeeded` | In library |
| `failed`, `needs_help` | Needs help |
| `failed`, otherwise | Missing |
| `shadowed` | Shadow run |
| `cancelled` | Cancelled |

A Release a Job gave up on is Refused on every page (Refusal, `release_refused`), never "given up" or "failed"; a step that took nothing reads Missing. The `placement script` Step reads Root, the Root it chose.

## Stages

Rust `Stage`, column `stage`. Fixed, in this order.

| Stage | snake_case | Meaning |
|---|---|---|
| Search | `search` | Ask Indexers for Releases. |
| Decide | `decide` | Parse Releases, run the Rule chain, and choose: most Parts held (a season pack first), then the highest Level, on target, closest to the target, then the tie-breaks of the Rank (the larger, Revision, seeders by order of magnitude, the Indexer's `priority`, the Release id). Something better than what is held is collected until `choose_after_hours` from its publish time before it is chosen. |
| Fetch | `fetch` | Hand the chosen Release to a download client. |
| Process | `process` | Run the Processor chain over the finished Download. |
| Place | `place` | Match files to Parts, verify them, and put them in the Library. |
| Announce | `announce` | Send Events to Sinks. |

## Engine

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Engine | `Engine`, `EngineSettings`, `IndexerSettings` | `engine` | Walks Jobs through the Stages; its worker runs inside `serve`. Crate `bowerbird-engine`, settings sections `engine`, `downloads` and `indexers` (when the worker polls Feeds, searches and combs). |
| Worker round | `Engine::pace`, `pacing` (`Pacer`, `Backoff`) | `bowerbird_worker_rounds_total` | One pass of the worker's Jobs loop: match and search what is due, then advance every running Job. Schedules run apart and are not counted; "pace" is the word for its timing, never "schedule". Once every `engine.poll_interval_seconds`, sooner when an operation wakes it. A test shows something does not happen by waiting a few rounds. |
| Plugins | `Plugins`, `Named` | | The plugins Jobs run over, chosen once in `main.rs`. `Named` gives one the name its step results carry. |
| Indexers | `Indexers` | | The Indexers in Config, built for their protocol and asked at every Search. The engine's trait; `bowerbird_indexers::Indexers` fills it. |
| Stall, give up | `DownloadSettings::give_up_after_minutes`, `stall::stalled` | `downloads.give_up_after_minutes` | What happens to a Download the client says is downloading that makes no progress for that long, whether it never got data (no seeders) or stopped: it is removed and its Release refused. Time queued or paused in the client does not count. Settings section `downloads`. |
| After placing, seeding | `AfterPlacing`, `job::Seeding` | `downloads.after_placing`, `remove_at_ratio`, `remove_after_days`, `job.seeding_since` | What happens to a Download once its files are placed: `keep` (default) leaves it in the client to seed, `remove` removes it and its files. A kept one is seeding until the worker removes it at a share ratio or after days since placing, or the client no longer has it. Bowerbird removes only Downloads a Job added, in its Client category. |
| Step outcome | `StepOutcome` | `outcome` | `ok`, `accepted`, `rejected` or `failed`. |
| Refusal | `Refusal`, `RefusalId`, `Untried` | `refusal`, `refusal_id`, `refusal_list`, `refusal_clear`, `refusal_cleared`, `untried`, `keep` | A Release refused for a Part, by name, with the reason: the download client would not add it (not a 401 or 403: see Indexer failing), its Download failed, stalled (see Stall, give up) or vanished from the client, came out far smaller than the Release said, held no video for the Part, was refused by a Processor or Verify, or had a container Bowerbird does not read while `engine.place_unchecked` is off (Unchecked). Decide rejects it for that Part from then on, and the Job tries the next Release at once. Not a Rule's reject. `refusal_list`'s `untried` names the acceptable Releases the Job found and never tried when it stopped; `refusal_clear` with `keep` forgets nothing, so the next search tries them. |
| Refusal cause | `RefusalCause` | `cause` | Which of those a Refusal was, as one word on `release_refused`: `not_added`, `failed`, `stalled`, `vanished`, `short`, `processor`, `verify`, `no_video`, `unchecked`. What `bowerbird_refusals_total` counts by; the reason says the rest. |

## Placement

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Placement | `Placement` | `placement` | One file put at a destination, atomically, by the first Placement method that works. What a Placer does per file. |
| Placement method | `PlacementMethod` | `placement_method` | How a file got there: `block_share` (`copy_file_range`), `reflink` (`FICLONE`), `hardlink` or `copy`. JSON field `method`. |
| Storage, filesystem preset | `Storage`, `FilesystemPreset` | `storage`, `filesystem` | How a storage path behaves: the Placement methods tried there, in order. A filesystem preset (`zfs` default, `btrfs`, `xfs`, `plain`) names an order; an explicit `placement_methods` list wins. Unset on a Root, its Probe decides. Set on a Root and for the Workspace (`engine.workspace_storage`). `place_file`'s `source_filesystem`/`destination_filesystem` report the detected filesystem, not a preset. Not the Store. |
| Probe | `StorageProbe`, `Placer::probe`, `RootProbe` | `root_storage`, `root_list` | Placing a small file once by each method inside a Root, by `serve` at startup, when the Library's Config changes, and while it fails as soon as the Root's folder appears or else every ten minutes, to learn its filesystem and what works there. Recorded per Root; `root_list` shows it beside Config. A Root mounted read-only, or one the process may not write, is `read_only`: nothing is written there and `root_list` gives it no effective methods. Its temporary files are named `.bowerbird-probe-<pid>-<n>`, and the next Probe removes those a crash left. |
| Guard | `bowerbird_library::guard`, `Clearance`, `Overwrite` | `guard` | The one way a file under a Root is deleted; nothing is overwritten, so a placement under the old file's name retires it first (`Overwrite::Retire`): the Placer runs a `Retire` between writing and naming the placing file. It checks, in the change's transaction, that the file is inside its Root with symlinks and `..` resolved, a regular file, a live media file of the Part being changed (a joined piece if a piece) and no other Title's file. A refusal keeps the file: in an upgrade it is a `guard` Step and the Part goes `needs_help`; in `title_remove` it is named in `kept`. Deleting in Bowerbird's own folders (Workspaces, caches, Config, probe and placing files) goes through `bowerbird_core::confined`. Table: [file-safety.md](file-safety.md). |
| Own folders, overlap | `OwnFolders` | `overlap` | The Data dir and the Config, Workspace and cache folders and the database file. No Root may hold one, lie in one other than the Data dir, or lie in another Root: Config refuses it at load and `config_plan`, and a Root a symlink has since made overlap is refused by scans (an `overlap` Scan refusal) and placements, and `root_list` shows it in `refused`. |
| Placing file | `DestinationPath::placing_path`, `is_placing_name`, `bowerbird_store::placing` | `placing` | The hidden `.<name>.bowerbird-<job id>` a placement writes beside its destination, then names the destination without replacing a file there; recorded in table `placing` before it is written. `place_file` names its own for a fresh job id. The worker removes recorded ones a crash left when it starts; a scan never sees them. |
| Fallback | `Fallback` | `fell_back` | A Placement method skipped because the filesystem could not do it. |
| Placed | `Placed` | | What a Placement reports: method, bytes, Fallbacks. |
| Source path, destination path | `SourcePath`, `DestinationPath` | `source`, `destination` | A Placement's two files. Newtypes so they cannot be swapped; not the video Source. |

## Library

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Naming scheme | `NamingScheme`, `NamingToken` | `naming` | The Library's templates for where a placed file goes under its Root: `folder` and `file`, and for an episode `folder`, `season_folder` and `episode_file`, with tokens `{title}`, `{year}`, `{quality}`, `{edition}`, `{season}`, `{number}`. `folder` must hold `{year}`. A Title whose files already have a folder in the Root (`ExistingFolder`) gets its next files there, never moved or renamed. |
| Library path | `LibraryPath` | `path` | A path in the Library, relative to its Root. |
| Live, replaced (retire) | `media_file::live`, `media_file::retiring`, `media_file::replace` | `replaced_by` | A media file is live until an upgrade replaces it or a scan marks it gone; the row stays either way. The replaced file is removed only once `guard::clear` has cleared it and the change has committed; a row the [Guard](#placement) refuses stays live beside the new one. |
| Gone | `media_file::mark_gone` | `gone`, `gone_at`, `confirm_gone`, `max_gone_percent`, `refused` | A media file `library_scan` found missing from disk; the row stays, its Part goes `skipped` and its Title raises a `file_gone` Warning: nothing is fetched by itself. A scan refuses a Root with more than `max_gone_percent` of its files gone, or empty, without `confirm_gone` (see Scan refusal); the other Roots go on. |
| Adopt | `Adopted` | `adopted` | Record a file already in a Root as a media file, creating its Title and Part when none match. A scan adopts by name; `library_adopt` (Event `library_adopted`) adopts one file a person identified, from a `title_search` pick. |
| Ignored | `Ignored` | `library_ignore`, `library_ignored` | A path in a Root a person said is not media: no scan lists or adopts it, or anything under it, again. Event `library_ignored`. |
| Library scan | `LibraryScan`, `RootScan` | `library_scan`, `first_adopted`, `first_unmatched`, `first_gone` | Walk every Root (or one) without changing it, tell film folders from show folders, adopt what is new (unless `auto_import` is off) and mark recorded files that are gone. Answers each Root's counts and the first 20 of each list. Run on request and by the `library_scan` Schedule. One Event `library_scanned` (`Event::LibraryScanned`) per Root that changed something, carrying the counts, never one per file; a scan that changed nothing only nudges `scan`. `root_list` gives each Root's last scan, quiet or not (`LastScan`): kept in memory, read from the last `library_scanned` after a restart. |
| Clues | `Clues`, `recognise` | | What a film file says about itself beyond its name: the title, year and IMDb or TMDB id in its container's tags (`Container`) or an `.nfo` beside it. Read for new films; they place a film its name cannot. |
| Season folder | | `season_folder` | A show folder's subfolder holding one season: `Season 01`, `Season 1`, `S01`, `Specials` (season 0). The Naming scheme's `season_folder` template writes one. |
| File numbering | `FileNumbering` | | Which Part of a show a file in a Root names: a Part number, an Air date or an Absolute number. A Part known only by the last two is seasonless until a match gives it the metadata's season and number. |
| Scan refusal | `ScanRefusal`, `ScanRefusalCause` | `refused`, `scan_refused`, `too_many_gone`, `empty`, `missing`, `unreadable`, `overlap`, `failed` | Why a scan changed nothing in a Root. Not a Refusal: no Release is involved. In `library_scan`'s answer and `root_list` (the latest, until a scan of the Root succeeds), and one open `scan_refused` Warning per Root, which names the Root (`Warning.root_id`) instead of a Title, takes no answer and closes when a scan of the Root succeeds. `library_scan` with `confirm_gone` scans past `too_many_gone` and `empty`. |
| Unmatchable | `Unmatchable`, `Unmatched`, `RootUnmatched` | `unmatched`, `reason`, `library_unmatched`, `under`, `waiting` | Why the scan left a file alone: `no_title`, `no_year`, `no_video`, `disc_folder`, `extra_video`, `no_episode`, `no_show_folder`, `not_utf8`, `unreadable`, `auto_import_off` (new, not adopted), `removed` (its Title was removed). `library_unmatched` reads a Page of each Root's last scan's (`RootUnmatched`: an `Unmatched` with its Root), by `root_id`, `reasons` and folder (`under`), with counts by Root and reason whatever the filters and `waiting`, those not `removed`. |

## Plugin points

| Term | Rust trait | snake_case | Meaning |
|---|---|---|---|
| Metadata source | `MetadataSource`, `MetadataSourceName`, `Sources`, `Watched`, `FilmSource`, `ShowSource`, `MetadataSettings` | `metadata_source`, `metadata`, `metadata.films`, `metadata.shows`, `tmdb`, `skyhook`, `radarr_metadata` | Title to Parts and release dates. Films come from `metadata.films` (`tmdb` or `radarr_metadata`), shows from `metadata.shows` (`tmdb` or `skyhook`), both `tmdb` by default; `Sources` sends each Kind to its one. TMDB (`Tmdb`, crate `bowerbird-tmdb`, settings section `tmdb`) needs a key. Skyhook (`Skyhook`, crate `bowerbird-skyhook`, section `skyhook`) is Sonarr's service over TheTVDB, for shows; Radarr's metadata service (`RadarrMetadata`, crate `bowerbird-radarr-metadata`, section `radarr_metadata`) is Radarr's, for films; neither needs a key, and `Watched` raises a `metadata_unavailable` Warning while one refuses or is down. Its operations (Search, Lookup, Match, Refresh) are in crate `bowerbird-metadata`; docs/architecture/metadata.md has what each source gives. |
| Indexer protocol | `IndexerProtocol`, `Protocol` | `indexer_protocol`, `protocol` | How an Indexer turns a query into Releases, and fetches a Release's link under its Rate limit and sign-in: `torznab` (Torznab and Newznab, the default) or `script` (an Indexer script). |
| Indexer script | `IndexerScript`, `IndexerScriptId`, `ScriptIndexer` | `indexer_script`, `script` | A Config item (`config/indexer_scripts/<id>.yaml`) or a built-in one (`public-json`, `json-rpc-tracker`, `rss-passkey`, `json-cookie`, `html-form`, one per Stub site; `header-key-json` for a real tracker's shape): a header (`hosts`, the `access` names it uses, the Kinds it can `search`, `feed` order `newest_first` or `none`, its Sign-in, `categories` site to Kind) and the Rhai `source` of the script protocol: `feed_request(feed)`, `search_request(query)`, `parse(response)`, optional `link_request(release)`, and with a form Sign-in `login(sign_in)`. Pure conversion: Bowerbird sends every request. A Config item replaces the built-in one of its id. |
| Sign-in | `SignIn` | `sign_in`: `none`, `cookie`, `form` | How an Indexer script's site knows who is asking, besides a key its requests carry as a marker: `cookie`, a cookie pasted from a browser into the Indexer's `access.cookie` and sent as the Cookie header; `form`, a sign-in the script's `login` describes, one Site request at a time (`()` once signed in), that Bowerbird sends. Not a Sign-in method, which is how people sign in to Bowerbird. indexers.md has what a person does when each fails. |
| Site session | `SiteSessions`, `SiteSession`, `SIGN_INS_PER_DAY` | `⟦access:session⟧` | The cookies a form Sign-in got, kept by Bowerbird per Indexer in memory alone and sent on its later Site requests and links; the script, `indexer_response`, logs and Events see only the marker. Signed in again when there is none or the script throws `signed_out`, at most `SIGN_INS_PER_DAY` (3) a UTC day. Not a Session, which is a person's sign-in to Bowerbird. |
| HTML node | `HtmlNode` | `html()`, `parse_html` | A parsed HTML page in an Indexer script, read with a small selector subset (`select`, `first`, `text`, `attr`). |
| Hosts | `Hosts` | `hosts` | The only hosts an Indexer script's requests and links may reach: its header's, plus the host of the Indexer's `url`. |
| Site request, Site response | `SiteRequest`, `SiteResponse` | `request`, `response` | What a script asks Bowerbird to send (method, url, query, headers, one of body, json or form, and a `state` handed back), and what came back (status, url, headers, body, state), every Secret value swapped back to its marker. |
| Page token | `PageToken`, `FeedPage` | `next` | Where the next Feed page starts, as the Indexer said: an offset, page number or site token, handed back unchanged. `feed_page(next)` returns a Feed page: its Releases, `next`, and what the Contract check dropped. |
| Typed failure | | `signed_out`, `site_said`, `changed`, `challenge` | What a script throws to say why a page or sign-in failed: signed out (`forbidden`; from `login`, the site turned the sign-in down), the site refused, the page is not the shape the script reads, or the site asks for a Challenge. |
| Challenge | | `challenge` | A second factor, a CAPTCHA or a browser check a site puts before its pages or sign-in. A script reports one where it can tell; Bowerbird never answers one, and the Indexer is failing (`refused`) until a person acts. |
| Parser | `Parser` | `parser` | Release name to fields. `FilmParser` for films, `ShowParser` for every show Kind. |
| Rule | `Rule` | `rule` | Accept or reject a Release, whatever its Profile: the right Title, seeders, dubs, hardcoded subs. |
| Download client | `DownloadClient` | `download_client` | Add, status, remove a Download. |
| Processor | `Processor` | `processor` | Change files after download, inside the Workspace. The ordered list is the processor chain. |
| Container reader | `ContainerReader`, `HeaderReader`, `Container`, `Picture` | `container_reader` | Read a video's container headers (duration, picture size) without decoding a frame. `HeaderReader` (crate `bowerbird-process`) reads Matroska, MP4, AVI and MPEG-TS (M2TS too); a transport stream's picture size comes from its sequence header (MPEG-2, VC-1, H.264, HEVC). |
| Matcher | `Matcher` | `matcher` | Files to Parts. `FilmMatcher` for films, `EpisodeMatcher` for every show Kind; `KindMatcher` picks one by the Title's Kind. |
| Placer | `Placer` | `placer` | Put files in the Library. |
| Sink | `Sink` | `sink` | Send Events out. The trait is `bowerbird_events::Sink`, not in `bowerbird_core::plugin`. |
| Workspace | `Workspace` | `workspace` | A copy of a Download that shares blocks where the filesystem can, never a hardlink. Processors change it, so the original keeps seeding. Made only when a Processor applies to the Download; files a Processor reads in place (`download`) are not copied. Not the Cargo workspace. |
| Unpack | `Unpack` | `unpack` | The Processor that extracts the videos in a Download's RAR and zip archives into the Workspace, one nested level deep. |
| Verify | `verify` | `verify` | Check each matched video's container before Place: readable, long enough for its Kind (shorter is a sample), and its resolution, which replaces the Release's claim on the media file's Quality. A video whose container is not read is Unchecked. |
| Unchecked | `Unchecked`, `plugin::unchecked` | `unchecked`, `engine.place_unchecked` | The container is one Bowerbird does not read: `disc` (ISO, IMG, VOB, or a file of a `VIDEO_TS` or `BDMV` folder) or `container` (WMV, FLV, …). A placed one had only its size held to the Profile's Levels; an adopted one, like every adopted file, was not checked. Verify refuses such a Release unless `engine.place_unchecked` (default off). The Title page lists such files. |
| Refuse | `Processed::Refused`, engine `refused` | `rejected` | Give up on a Release the client would not add, or a downloaded one that cannot give its Parts what it claimed (encrypted, damaged, a sample, meeting no Level of the Profile once Verify reads its resolution and running time, or Unchecked while `engine.place_unchecked` is off). The step result says why, and it becomes a Refusal. |
| Fake | `Fake<Trait>`, e.g. `FakePlacer` | | An in-memory plugin for tests, in `bowerbird_core::fake` behind the `fake` feature. |
| Stub | `Stubs`, `StubSettings`, `QbittorrentStubSettings`, `JellyfinCall`, `REQUESTS_PATH` | | A dumb HTTP stand-in for an outside service (TMDB, Skyhook and Radarr's metadata service on the TMDB Stub's port (`skyhook_url`, `radarr_metadata_url`), a Torznab Indexer, qBittorrent, Jellyfin, Radarr, Sonarr) that Bowerbird's real clients talk to. Its own crate and binary, `bowerbird-stubs`, not part of the product. Not a Fake, which replaces the client itself. Each counts the calls it took at `/debug/requests`; Jellyfin's `/debug/calls` is different, the announcements it recorded. |
| Generated catalogue | `GeneratedCatalogue`, `Stubs::start_generated` | `--generate-films`, `--generate-shows` | A Stub catalogue of any size made from a seed (films, shows, seasons, episodes, Releases, Radarr and Sonarr lists), served instead of the hand-written one, which stays the default. The same seed and sizes always give the same catalogue. |
| Stub library tree | `LibraryTree`, `write_library_tree` | `bowerbird-stubs library` | Tiny files under a films Root and a shows Root matching a Generated catalogue, named the ways real libraries are, with some junk. |
| Trouble | `Trouble`, `Troubled`, `GeneratedCatalogue::troubled` | `stall`, `noseeds`, `error`, `sample`, `reject`, `encrypted` | A way a film's best Release goes wrong in the Stubs: one of the Misbehaviours the torrent client Stub acts out (by Release group), or every Release behind a password. Every Generated catalogue has one wanted film of each (out, off disk, monitored in Radarr under `HD-1080p`); `bowerbird-stubs library` prints them and the Stubs log them at start. |
| Rehearsal | | `docs/rehearsal.md` | Bowerbird run natively against a Generated catalogue and its Stub library tree at full size, timed step by step. Its cut-down guard is a `stubs_flow.rs` case. |
| Wait | `bowerbird_stubs::wait::until`, `TimedOut` | | How a test waits: for a condition it checks again and again up to a deadline, never for a length of time. On timeout it says what it waited for and the state it last saw. `no_sleeps.rs` fails on a `sleep(` anywhere else in test code. |
| Playground | | `playground/` | Bowerbird and the Stubs run together, by Docker Compose or two `cargo run`s, to try the whole flow with no keys and no network. |
| Playground clock | `date::PlaygroundClock`, `date::now_seconds`, `date::instant`, `date::real_wait` | `serve --playground-clock`, `bowerbird-stubs --clock`, `RATE@SINCE` | Time running RATE times real time from SINCE, for Bowerbird (SQL's `'now'` included) and the Stubs alike, so every real interval passes in minutes. Only a hand-given flag sets it, never Settings. |
| Stub site | `SITE_API_KEY`, `SITE_PASSKEY`, `SITE_USER`, `SITE_PASSWORD`, `SITE_COOKIE`, `Stubs::site_sessions`, `Stubs::site_sign_ins` | `/sites/rpc`, `/sites/rss`, `/sites/public`, `/sites/cookie`, `/sites/form` | A tracker-shaped site on the Torznab Stub's port, over its catalogue and Feed, for Indexer scripts to be written against: JSON-RPC with an API key, RSS with a passkey plus a JSON search, public JSON with magnets, JSON behind a pasted cookie, HTML behind a form sign-in. Its keys, password and cookie are fixed test values. |
| Site fault | `SiteFault` | `/fault/<fault>/sites/...`: `signed-out`, `reshaped`, `empty`, `unlinked`, `expired`, `second-factor`, `slow-<seconds>` | A way a Stub site misbehaves, chosen by the Indexer's `url`. Not a Trouble, which is a film's Release going wrong in the torrent client Stub. |
| Link answer | `Ask::torrent_files` | `/links/torrent/sites/...` | How a Stub site's torrent link answers: a redirect to the magnet by default, a torrent file under `links/torrent/`. The Torznab Stub's `/files/` does the same. |
| Out-today film | `OUT_TODAY`, `OUT_TODAY_SEQUENCE`, `Film::out_today`, `StubRelease::after_first_asked`, `Stubs::hold_feed_at` | `out_today` | The Stubs' made-up film (Kestrel Point), out on digital the day they start. The Torznab Stub publishes its Releases (1080p web, 2160p web, a PROPER, a remux) minutes apart from its first search, through search and the Feed alike, so a Want for it collects before it chooses. Not in the usual Feed or the week Feed. |
| Soak | | `playground/rehearsal/soak.mjs` | A Rehearsal left running for a simulated week on the Playground clock, sampled every simulated hour, against the Torznab Stub's week Feed (`/week/api`). |

## Crossing the plugin points

The data the plugin-point traits take and return. `Release`, `ParsedRelease`, `Profile` and `ExternalIds` are at the `bowerbird_core` root; the rest sit beside their trait in `bowerbird_core::plugin`.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| External ids | `ExternalIds` | `ids` | A Title's or Release's ids in outside databases: `tmdb_id`, `imdb_id`, `tvdb_id`. |
| Title query | `TitleQuery` | | What a Metadata source is asked: Kind, name, year. |
| Title metadata | `TitleMetadata`, `PartMetadata` | | What a Metadata source knows about a Title and each of its Parts. |
| Show status | `ShowStatus` | `status` | Whether a show is `continuing` or `ended` (cancelled too), on `TitleMetadata`. |
| Show type | `ShowType`, `TitleFacts::show_type`, `Title::show_type` | `show_type` | What sort of show the Metadata source says a show is: `scripted`, `miniseries`, `talk_show`, `news`, `reality` or `documentary`; a word the source adds later is no type. The Classifier makes it a Tag (`miniseries`, `talk-show`, `news`, `reality`, `documentary`; none for `scripted`); it changes nothing else, so a miniseries still gets a season folder. A talk or news show gives `title_lookup` a `suggested_kind` of `daily_show`, never applied by itself. |
| Release dates | `ReleaseDates` | `release_dates` | When a Part comes out: `cinema`, `digital`, `physical` for a film, `air` (first broadcast or stream) for an episode. Not a Release. |
| Search query | `SearchQuery` | | What the Search stage asks every Indexer: Kind, name, year, External ids, and a show's Part as season and number, air date for a daily show, or an anime's absolute number. |
| Download link | `DownloadLink` | `link` | Where a Release is fetched from: a magnet or a torrent URL, as stored and shown, each of its Indexer's secret values a Secret marker. Its Indexer fetches it (`IndexerProtocol::fetch_link`), never the Download client. |
| Access | `Access` | `access` | An Indexer's named secret values (`api_key`, `passkey`, `cookie`), resolved from its Config: what its links and Site responses are marked against and its requests filled from. Torznab's one is `api_key`; a script Indexer's are its `access` map, by the names `access(name)` takes, plus `cookie` for a cookie Sign-in. |
| Listing, Listing page | `Listing`, `ListingPage` | `listings`, `next` | The contract: one release as a site reports it (`name`, `link`, `site_id`, `bytes`, `seeders`, `leechers`, `published_at`, `category`, `kind`, `ids`, `info_url`, `info_hash`, `download_factor`, `upload_factor`, `flags`, `seed_rule`), and what one Site response yields. Read with unknown fields refused. |
| Recent Site responses | `RecentResponses`, `RecentResponse` | `indexer_response`, `responses` | A script Indexer's last 4 Site requests and responses, markers only, bodies cut at 256 KiB, in memory since start: what an agent repairs a script and writes a Fixture from. |
| Listing report | `ListingReport`, `ListingDrop` | `listings`, `read`, `dropped` | What the Contract check made of one Listing in `indexer_test`: the fields it gave, and for a dropped one the reason, field and value. |
| Site id | `Listing::site_id` | `site_id` | The site's own torrent id; joins the Release id. Absent on Torznab. |
| Contract check | `Contract`, `Checked`, `DropReason`, `Dropped` | `dropped`, `bowerbird_indexer_listings_dropped_total` | Turns Listings into Releases, dropping one that breaks the contract and counting it by reason (`no_name`, `no_link`, `bad_link`, `no_published_at`, `bad_published_at`, `bad_bytes`, `bad_peers`, `bad_info_url`, `bad_info_hash`, `bad_number`). More than half dropped fails the page. `feed_list` and `indexer_test` show the counts. |
| Secret marker | `SecretMarker` | | What stands in a Download link, an error or a log line for one of its Indexer's secret values: `⟦access:api_key⟧`; `:b64`, `:b64url`, `:hex`, `:sha1` or `:sha256` after the name where the site echoed it transformed; `:pct` or `:pct2` last where it was percent-encoded once or twice. |
| Filled link | `FilledLink` | | A Download link with its markers filled, or a link off the wire such as a redirect to a magnet: what goes in a request and nowhere else. No `Display`, no `Serialize`. |
| Fetched link | `FetchedLink`, `TorrentFile` | | What the Indexer's fetch of a Download link gives the Download client to add: a torrent file or a magnet. |
| Candidate | `Candidate` | | What a Rule reads: the Release, its Parsed release and the Title. |
| Decision | `Decision` | `decision` | One Rule's Verdict and reason for one Release. |
| Verdict | `Verdict` | `verdict` | `accept` or `reject`. |
| Rule chain | `RuleChain` | | The fixed Rules every Release passes, run in order. Crate `bowerbird-rules`. |
| Chain decision | `ChainDecision`, `RuleDecision` | `rules[]` | What the whole Rule chain says about one Release: Verdict, and each Rule's Decision by name. |
| Built-in Profile | `builtin_profiles` | | `4k-preferred`, `4k-bluray`, `1080p`, `any`: YAML in the binary, written as a person would; a Config Profile with the same id replaces one. |
| Profile origin | `ProfileOrigin`, `ProfileSummary` | `origin`, `profile_list` | Where a Profile is defined: `builtin` or `config`; not a setting's Origin. `profile_list` returns each Profile with its origin and its Levels as written, each with what it comes to for a two-hour film (`two_hours`). |
| Profiles | `Profiles`, `CompiledProfile` | | Every Profile by id, Config's over the built-in ones, and each compiled: what Decide, `release_explain` and `profile_check` judge a Quality with. |
| Profile check | `ProfileCheck`, `LevelCheck` | `profile_check`, `levels[]`, `level`, `on_target`, `lacked`, `why` | Judge a release name or a Quality, with its size and running time, against a Profile, stored or a draft: the Level it meets, whether on target, and for each Level why it did or did not take it, in words with the numbers. |
| Upgrade | `CompiledProfile::upgrade`, `Upgrade` | `upgrade`, `is_upgrade` | A Release that replaces the media file on disk: at a higher Level, or at the same Level and on target while the file is not. A file that meets no Level is never replaced, but a cam. |
| Client download id | `ClientDownloadId` | `client_download_id` | A Download client's own id for a Download, e.g. an info hash. |
| Info hash | `InfoHash` | | A torrent's v1 id: SHA-1 of its `info` dictionary. qBittorrent's Client download id. |
| Download status | `DownloadStatus` | `status` | A Download's state, progress, bytes, speed, seconds left and files, as its client reports them. |
| Download state | `DownloadState` | `state` | `queued`, `downloading`, `paused`, `completed`, `failed`. |
| Download progress | `DownloadProgress` | `Job::download`, `downloads` | A running Download's latest Download status without its files, with the Parts it is for. On a Job, `download` is its Download's progress; `title_get` and `title_list` list them as `downloads`. Its `state` tells a queued Download from one downloading; their Parts are `downloading` either way. |
| Download file | `DownloadFile` | `files[]` | One file of a Download or Workspace: path and bytes. |
| File match | `FileMatch` | | A file the Matcher assigned to a Part. |

## Indexers

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Torznab | `Torznab` | `torznab` | The Indexer protocol Prowlarr and Jackett speak; one `Torznab` value per Indexer. Crate `bowerbird-torznab`. |
| Capabilities | `Capabilities` | `capabilities` | What an Indexer's `t=caps` says: search modes and their parameters, page limit, categories. |
| Feed | `Feed`, `IndexerProtocol::feed_page` | `feed`, `feed_list`, `feed_poll` | An Indexer's list of its newest Releases (Torznab: a search with no query). The `feed_poll` Schedule polls each Indexer's Feed, no more often than the Indexer's own `feed_interval_minutes`, judges every Release it has not seen against everything missing or wanting better, and starts a Job for a match, or hands it to the Job already collecting for those Parts. An Indexer with `feed: false`, or whose last poll failed, has no usable Feed and is searched by the `missing_search` Schedule instead. `feed_list` shows each one's last poll. |
| Cursor | `Cursor` | `cursor` | The newest Release a Feed's last complete poll processed. The next poll pages back until it reaches it. |
| Gap | `Event::FeedGap` | `gap_open`, `feed_gap` | A poll that did not reach its Cursor within `indexers.feed_max_pages`: Releases may have been missed, so the comb catches up. |
| Comb | | `indexers.comb_per_hour` | The worker's slow, steady search over everything missing or wanting better, oldest searched first, faster for a while after a Gap. |
| Seen | | `release_seen` | A Release id a Feed showed: never judged again. |
| Daily quota | `RateLimit::per_day`, `Quota`, `QuotaToday` | `per_day`, `quota`, `indexer_list` | Calls of every kind an Indexer may take from 00:00 UTC to the next. Once spent, its calls fail at once until the reset. `indexer_list` shows `used`, `left` and `resets_at`. |
| Category | `Category` | `categories` | A Newznab category number, e.g. `2000` films. `Category` is a caps entry (number and name); `Release.categories` holds bare numbers, and an Indexer's `categories` maps its own numbers to standard ones. An Indexer script's `categories` and a Listing's `category` are the site's own words, mapped to a Kind. |

## Parsing

What the Parser reads from a Release name.

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Parsed release | `ParsedRelease` | `parsed_release` | Everything one Release name says: titles, year, edition, Quality, Revision, group, Languages, Hardcoded subs and, for a show, its numbering. Its titles are names as written, not Titles. |
| Absolute number | `AbsoluteNumbers` | `absolute_numbers`, `absolute` | A Part's position across all seasons, as anime names it: the source's own (`Part::absolute`, from Skyhook) when the Title's source gives them, else counted outside specials. `AbsoluteNumbers` is the one lookup, used by Decide, the match and the scan. `SearchQuery.absolute` carries an anime Part's. |
| Air date | | `air_date` | The day a daily show's Part aired, `YYYY-MM-DD`; what its name gives instead of numbers. |
| Season pack | | | A Release of whole seasons: seasons and no Part named, `ParsedRelease::is_season_pack()`. Not a partial season or a lone special. A full season wins over single episodes whatever their Level, but only when the episodes it fills or betters number more than one (missing in the Scope and not downloading under another Job, or held by a file it is better than; one another Job is still searching for counts but stays with that Job); for one, that episode's own Release is waited for (`RuledOut::OneMissing`). It replaces only the episodes it betters. |
| Season part | | `season_part` | The `2` of `S03 Part 2` or `S03 Vol.2`: a Release holding some of a season's Parts, not saying which. |
| Quality | `Quality` | `quality` | What a Release or a media file has: source, resolution, modifier, codec, HDR, audio, and size in bytes per Part (a pack's size over the Parts it holds). What Levels and `except` read; no ranking in it. |
| Quality words | `bowerbird_core::words`, `qualityLabel` (UI) | | The one way a Quality and a size are written for people: `Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8 GB`. Sizes are decimal, GB from 1 GB up and MB below, per hour as `17.5 GB/h` (`words::per_hour`); two sizes compared share the larger's unit. `Quality`'s `Display` is it. Never wire words (`blu_ray`) or a Rule's id in a reason. |
| Source | `Source` | `source` | Where the video came from: `cam` … `blu_ray`. |
| Resolution | `Resolution` | `resolution` | `480p` (all SD below 576), `576p`, `720p`, `1080p`, `2160p`. |
| Modifier | `Modifier` | `modifier` | What was done to the source: `remux`, `disc` (full disc image), `raw`, `screener`, `regional`. |
| Revision | `Revision` | `revision` | How often a release was redone: version 1, raised by PROPER, REPACK or `v2`. Among otherwise equal Releases the higher ranks first; it never makes an upgrade. |
| Codec | `Codec` | `codec` | The video codec: `xvid` … `av1`. |
| HDR | `Hdr` | `hdr` | `hdr10`, `hdr10_plus`, `dolby_vision`, `hlg`. |
| Audio | `Audio` | `audio` | The main audio format: `aac` … `truehd`. |
| Hardcoded subs | `HardcodedSubs` | `hardcoded_subs` | Subtitles burned into the picture: `generic` (HC, SUBBED) or a language tag as written, e.g. `KORSUB`. |
| Release group | | `group` | Who made a Release, usually the `-GROUP` suffix. |
| Edition | | `edition` | A cut of a film, as written: `Director's Cut`, `IMAX`. |
| Language | `Language` | `language` | An audio language; `original` is the film's own, whatever it is. |

## Import

Bringing over once what a person's Radarr and Sonarr hold, at setup or by operation. Crate `bowerbird-import`. Not the Library scan, which adopts by name what it finds on disk; `auto_import` is the scan's (#405).

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Import | `import_item`, `ImportCounts`, `ImportState`, `Event::ImportFinished`, `Nudge::Import` | `import_check`, `import_run`, `import_get`, `counts`, `import_finished` | Reading a Radarr, a Sonarr or both once and bringing what they hold into the Library: each film or show becomes a Title with its ids, the files it has under a Root are adopted where they lie, its tags become Tags, and what it monitors and has no file of becomes a Want under the step's Profile. Never writes to them; only adds, so a second run finishes a stopped one. `import_check` counts without changing anything; `import_run` answers at once and runs on, one at a time; `import_get` reads its counts. One `import_finished` per run that changed something. [import.md](import.md). |
| Import source | `ImportSource`, `ApiKey` | `radarr`, `sonarr`, `radarr_url`, `radarr_api_key`, `sonarr_url`, `sonarr_api_key` | Radarr (films) or Sonarr (shows), read over its v3 API with the address and API key given in the call. The key is never stored, logged or answered. |
| Source item | `SourceItem`, `SourceFile`, `ShowMonitoring` | `monitored` | A film or show as its source holds it: its ids, whether it is monitored, its files by the source's path, its tag labels, and for a show which seasons and episodes are monitored, held, and whether new ones are (`follow`). Monitoring maps to a Scope: a fully monitored season is a chosen season, the rest chosen by episode, every season whole is `"all"`; following is `future`. |
| Outside every Root | `Roots::locate` | `outside`, `files_outside` | A file a source holds at a path under no Root: counted and listed, never adopted or moved, and not wanted. |

## Operations and surfaces

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Operation | `Operation` | `operation` | One capability, defined once, reachable from every surface. |
| Registry | `Registry` | `registry` | Holds every Operation; the single dispatch path. |
| Operation spec | `OperationSpec` | | A registered Operation with its types erased: name, description, schemas. |
| Surface | | `surface` | A way to reach Operations: REST, MCP or CLI. Crates `bowerbird-rest`, `bowerbird-mcp`; the CLI is in the binary. |
| Caller | `Caller` | `caller` | Who is calling, resolved by the surface. `Local`: whoever runs the binary (CLI, MCP over stdio). `Webhook { name }`: an inbound Webhook. `User`: signed in by a Session or a Token. `Seed`: the Token of a Seed without a User. HTTP has no Caller without one of these, so nothing runs. |
| Call context | `CallContext` | | Per-call input besides the arguments: the Caller, later cancellation. |
| Operation error | `OperationError`, `ErrorKind` | `error`, `kind` | The one error shape every surface renders: kind, message, hint. |
| Page | `Page`, `Offset`, `Limit`, `bowerbird_core::page` | `offset`, `limit`, `items`, `total`, `next_offset` | How every list operation answers a long list: it takes `offset` (default 0) and `limit` (1 to 500, default 100) and answers `items` with `total` across every page and `next_offset`, null on the last. Not a UI page. A list that stays short says why in `UNPAGED` (`crates/bowerbird/src/lists.rs`). |
| UI | | `ui` | The web app humans browse, served at `/`. A client of the REST surface, not a Surface itself. Source in `ui/`, embedded by `bowerbird-ui`. |
| Search bar | `SearchBar` (UI) | | The UI's one field for finding a film or show by name: Local search at every key, then the Metadata source (`title_search`) after a pause, in one list with each title once. It never lists the Library; a Known result is marked and opens its Title or Want. Not the Search stage, which asks Indexers. |
| Settings subpage | `SettingsPage` (UI), `ui/src/settings-homes.json` | `/settings/<page>` | One area of the UI's Settings, e.g. Library, Indexers, Metadata or Advanced, with the setting keys and Config kinds it shows. Each key and kind is homed on exactly one, by the longest key prefix listed; Advanced holds whole sections no other page claims. |

## Auth

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| User | `User`, `UserId`, `Email` | `user`, `user_id`, `email`, `user_add`, `user_list`, `user_set`, `user_remove` | Someone who signs in, by password, OIDC or both. A user is their email, lowercased; there are no roles. |
| Display name | | `display_name` | What the UI calls a User, chosen at their first sign-in and changed with `user_set`. |
| Sign-in method | | `auth.password`, `auth.oidc` | How people sign in: email and password, OIDC, or both. An OIDC sign-in adds its User from the verified email. |
| Setup | `SETUP_PATH`, `ANONYMOUS_PATHS` | `/auth/setup`, `/setup` | Creating the first User, by email and password or a first OIDC sign-in, whenever no User exists. The one write without a Session or Token; until it is done every UI address is the setup page (`/setup`) and nothing else works over HTTP. |
| Seed | `SeedSettings` | `auth.seed` | A User, password and Token that settings make sure of at every start, for the playground and tests. A seeded Token without a User belongs to nobody and leaves Setup to do. |
| Session | `SessionId`, `SessionClaims` | `session`, `revoked_session`, `sessions_ended_through` | One sign-in to the UI: a JWT under the Signing key, kept in the browser's local storage and sent as `Authorization: Bearer`. Its id is the `jti`. Sign-out revokes one; a password reset ends all of a User's so far. |
| Signing key | `SigningKey` | `<database>-session.key` | The 256-bit HMAC key every Session is signed with, a file beside the database made at the first `serve` start. |
| Token | `Token`, `TokenId` | `token`, `token_id`, `token_add`, `token_list`, `token_remove` | A bearer credential for REST, MCP and the CLI's `--server` that signs in as its User; agents use these. Its value is shown once and stored hashed. |
| Token value | `TokenValue`, `ValueHash` | `value`, `value_hash` | The random secret behind a Token, starting with `bbt_`. `TokenValue` also carries a presented Session's JWT, so neither is logged. |
| Credential | `Credential` | | A bearer value as presented on a request, before it is verified: a Token by its prefix, else a Session. |

## Cross-cutting

| Term | Rust | snake_case | Meaning |
|---|---|---|---|
| Event | `Event`, `EventId` | `event`, `event_id`, `name` | Something that happened, on the internal bus and in the event log. `name` is its discriminator in JSON and in the log. |
| Release chosen, grabbed, placed | `Event::ReleaseChosen`, `ReleaseGrabbed`, `ReleasePlaced` | `release_chosen`, `release_grabbed`, `release_placed` | One Event per Job step from Decide to Place, each with the Job, Title, Want id (if any), Parts and Release name: Decide chose it (not in shadow mode), Fetch handed it to the client, Place put files in the Library (each Part also gets `part_available`). |
| Placement defaulted | `Event::PlacementDefaulted` | `placement_defaulted` | The Placement script failed or named a Root that does not exist, so a Title's files went to the default Root; with the reason. |
| Indexer failing | `Event::IndexerFailing`, `FailingCause`, `WarningKind::IndexerFailing` | `indexer_failing`, `failing`, `failing_cause`, `link_error` | An Indexer that needs a person: it refused a Feed poll or search or turned down a Release link (`refused`, `link_refused`: 401, 403, a script's `signed_out`, usually a wrong or expired key), or its script is out of step with its site (`changed`, `mostly_dropped`). Not a Refusal, though a cause is named `refused`: no Release is refused. One `indexer_failing` Warning per Indexer while it lasts (`Warning.indexer_id`), the Feed's `failing` says why, and its `link_error` too while Jobs wait for links. indexers.md has which cause clears how. A site merely down is not failing. |
| Release refused, part needs help | `Event::ReleaseRefused`, `PartNeedsHelp` | `release_refused`, `part_needs_help` | A Refusal, with the Job, Title, Want id, Parts, Release name, reason and Refusal cause; a Part gone `needs_help` after too many, with how many and why said once, and their names as `release_names`. |
| Event log | | `event_log` | The `event` table: append-only, except that Retention deletes old Events. |
| Retention | `retention`, `Retention`, `Pruned`, `EventLogSettings`, `JobHistorySettings`, `Event::HistoryPruned` | `events.keep_days`, `jobs.keep_days`, `history_pruned` | Deleting Events (default after 365 days) and finished Jobs with their step results (after 90), in small batches, run by the `retention` Schedule. Never what an open Want, open Warning, Refusal or unfinished Sink still needs, nor each Part's latest Job. |
| Schedule | `Schedule`, `ScheduleId`, `ScheduleName`, `Schedules`, `BuiltIn`, `BUILT_IN` | `schedule`, `schedule_list`, `schedule_get`, `schedule_set`, `schedule_run`, `schedule_changed`, `schedules.defaults` | One of five fixed timed jobs (`feed_poll`, `missing_search`, `library_scan`, `title_refresh`, `retention`): on or off, `when` it runs, its next run and its last few runs. Defaults from `BUILT_IN`, overridden by `schedules.defaults.<name>`. The `schedule` table's columns are `enabled` and `timing`, not `on` and `when`, which are SQL keywords. [schedules.md](schedules.md). |
| When | `When`, `TimeUnit` | `when`, `every`, `unit` | How often a Schedule runs: every N `minutes`, `hours` or `days`, counted from the last run's start. No time of day. |
| Schedule run | `ScheduleRun`, `ScheduleRunId`, `Outcome`, `Event::ScheduleRan`, `Nudge::Schedule` | `schedule_run`, `schedule_ran`, `running_since`, `outcome` | One run of a Schedule, on time or by `schedule_run` (`by` the Caller), in any process on the store, never two at once. `outcome` says what it did in a few words. `schedule_run` names both the run-now operation and the table of runs; the operation's type is `ScheduleRunNow`. The last 10 are kept per Schedule; one that ends is an Event unless it did nothing (`Outcome::nothing`). |
| Onboarding | `OnboardingState`, `Event::OnboardingSkipped`, `ONBOARDING_PATH` | `onboarding_get`, `onboarding_skip`, `root_add`, `onboarding_skipped`, `/start` | After Setup, signed in: add media paths (Roots), an Import (skippable), then time the first scan. Each step reopens at `/start?step=<paths|import|scan>`; Settings > Library links to Onboarding and to the Import. Unfinished while the Library has no Root and nobody skipped. |
| Logged event | `LoggedEvent` | | An Event with its event log `id` and `happened_at`: what the bus carries, Sinks send and `event_list` returns. |
| Event bus | `EventBus` | `event_bus` | The in-process broadcast of Logged events, published after commit. |
| Sink cursor | `SinkName` | `sink_cursor` | The last Event a Sink is done with, delivered or skipped; the table also holds the Sink's state for `sink_list`. Keyed `<config kind>/<id>` (`SinkName`); outside the table a Sink is named by `kind` and `id`, as in `ConfigChange`. |
| Sink failing | `Event::SinkFailing`, `SinkStatus` | `sink_failing`, `sink_list`, `failing`, `failed_at`, `fallback` | A Sink could not send: logged once per reason, and shown by `sink_list` as `failing` until a send works. `fallback` is why a Jellyfin sink last refreshed the whole library instead of the folders that changed. |
| Nudge | `Nudge` | `nudge` | A hint on the Event bus that something changed without an Event: a Download's progress, a Job started or moved, a Feed read, a Title's metadata read again, a Root's scan started or ended (`scan`), an Import started, moved on or ended (`import`), a Sink's state, a Schedule's run started, or ended having done nothing (`schedule`). Never logged; lost when nobody listens. |
| Live stream | `LIVE_PATH`, `LiveMessage`, `Hub` (UI) | `/api/v1/live` | The server-sent events the UI reads: Logged events in log order with their ids, Nudges, and `reload` when the browser should re-read its pages instead of catching up. One per browser: the Hub (`ui/src/live-hub.ts`) holds it in a SharedWorker and every tab of the origin joins it. |
| Webhook | `Webhook`, `WebhookId` | `webhook` | An inbound HTTP trigger that calls an Operation. Defined in config. |
| Events | `Events` | | What `serve` runs beside the registry: the Sinks, inbound Webhooks and the Live stream. Not a list of Events. |
| Webhook sink | `WebhookSink`, `WebhookSinkId` | `webhook_sink`, `headers` | A Sink that POSTs Events to a URL, with optional `headers` whose values are Secrets. Defined in config. |
| Jellyfin sink | `JellyfinSink`, `JellyfinSinkId` | `jellyfin_sink`, `batch_seconds` | Announce to Jellyfin: the folders whose files were placed or deleted, batched over `batch_seconds`. Defined in config. |
| Script | `Script` | `script` | Rhai code behind an Indexer protocol, a Profile's `except`, a Processor or the Placement script. |
| Script host | `ScriptHost` | `script_host` | Compiles Scripts and runs them under limits. Its `ScriptError` adds line and column for `script_check` and converts to an Operation error everywhere else. |
| Host function | | `host_function` | A Rust function the Script host hands to Scripts: their only way to reach outside. |
| Entry function | `ScriptFunction` | `function` | The Script function a caller names; it takes one input and returns one output. |
| Settings | `Settings` | `settings` | How the process runs: `settings.yaml`, Saved settings, environment and flags; flags win over env, env over saved, saved over file. `Settings` is the loader that sections are claimed from. Not the UI's Settings (`/settings/<page>`), whose subpages are in Settings subpage. |
| Settings section | `SettingsSection`, `<Area>Settings` | | Part of the Settings under its own top-level key, e.g. `ServeSettings` at `serve`. A crate claims one or more. |
| Data dir | `PathsSettings::data_dir` | `paths.data_dir` | The directory every relative path in the Settings starts from. |
| Secret | `Secret`, `SecretRef`, `SECRET_VALUE_REFUSED` | `secret` | A setting or Config field given by reference (`env` or `file`), resolved when it loads and never printed. Anything else, a value above all, is refused without being quoted back. |
| Secret input | | `writeOnly` | An Operation input the CLI never takes as a flag, marked `writeOnly: true` in its schema. |
| Effective settings | `Effective` | `settings_effective` | The Settings after every section is claimed: merged values with defaults, the Origin of each, and the composed schema. |
| Origin | `Origin` | `origin` | Where a setting's value came from: default, file, saved, environment or flag. |
| Saved settings | `SavedSettings`, `SAVED_FILE`, `Event::SettingsSaved` | `settings_get`, `settings_save`, `settings.saved.yaml`, `settings_saved`, `restart` | Settings changed through `settings_save` (a Settings subpage or an agent), kept in `settings.saved.yaml` under the Data dir and read at the next start. `restart` lists the saved keys the running process does not use yet. |
| Field | `Field`, `Shape`, `fields_of` | `fields`, `shape`, `locked` | One key of a settings section or Config kind as an input sees it, read from its JSON Schema: YAML key, shape (`text`, `integer`, `number`, `switch`, `choice`, `secret`, `list`, `map`, `group`, `any`), default, choices or range. A `locked` Field names why no operation changes it: a section's `LOCKED` key, or one the environment or a flag sets. |
| Draft | `DraftProvider`, `useDraft` (UI) | | A Settings subpage's unsaved edits, settings and Config items alike, sent in one `settings_save`. |
| Store | `Store`, `StoreSettings` | `store` | The one SQLite file holding state and the event log. Crate `bowerbird-store`. |
| Migrations | `Migrations` | `migrations` | One area's tables, as embedded SQL migrations applied in order. |
| Config | `Config`, `ConfigSettings` | `config` | The declarative files agents manage (Indexers, Profiles, the Library, Webhooks, Webhook sinks, Jellyfin sinks), changed only by plan and apply, or `settings_save`: Bowerbird writes the files, agents never touch them (#159 9.6). Edited as Fields on the Settings subpages. Crate `bowerbird-config`. |
| Config kind | `ConfigKind`, `KindItems` | `kind` | One sort of Config item, e.g. `library`, with its folder and schema. Owned by the crate that uses it. Not a media Kind. `config_list` returns each with its items. |
| Config item | `Item`, `ConfigItemId` | `item`, `id`, `text` | One file in a Config kind's folder; its id is the file name without `.yaml`. Read as data (`item`) and as the file (`text`). |
| Kind receiver | `KindReceiver` | | A kind's valid items by id, replaced on every apply. |
| Plan, apply | `Plan`, `Applied`, `Change`, `PlannedChange`, `ConfigChange`, `Commit` | `plan`, `apply`, `changes`, `diff`, `warnings` | A dry run that returns a diff and validation errors, then the change. `Commit::Plan`/`Apply` picks one in a store call. `Change` is requested, `PlannedChange` adds the field diff, the file's line `diff` and `warnings`, `ConfigChange` is what the `config_applied` Event records with who applied it (`by`). |
| Plan base | `Plan::base` | `base` | A hash of the files a Config plan read. `config_apply` takes it back and refuses with `conflict` if any of them changed since, so a change made in between is never overwritten. |
| Config action | `ConfigAction` | `action` | What a change does to an item: `create`, `update` or `delete`. |
| Field diff | `FieldDiff` | `fields` | One field of an item that a change alters, with its value before and after. |
| Validation error | `ValidationError`, `ItemError`, `SaveFieldError` | `errors`, `field` | Why an item is refused, naming the field by dotted path. |
| Observability | `Observability`, `ObservabilitySettings` | `observability` | Logs, metrics and error reports about the running process. |
| Gauges | `SetGauges`, `ScrapeRecorder`, `<area>::gauges::set`, `Engine::set_gauges` | `/metrics` | Metrics each area reads from the store on a `/metrics` scrape, into a recorder made fresh for each read so a series removed from Config drops out; listed in [metrics.md](../metrics.md). |
| Health probe | | `/livez`, `/health` | An unauthenticated route the kubelet polls: `/livez` for liveness, `/health` for whether the store answers. |
| Memory cache | `MemoryCache` | `memory_cache` | Values kept in the process and lost at a restart, such as an answer that must be searched in Rust (`searched_titles`, 24 h). |
| File cache | `FileCache` | `file_cache` | Responses fetched from outside, kept on disk by URL with expiry and a sweep. |
| Caches | `Caches` | | Every Memory cache and File cache in the process, by name; what `cache_stats`, `cache_clear` and the sweep act on. |
| Cache usage, cache kind | `CacheUsage`, `CacheKind` | `caches[]`, `kind` | One cache's row in `cache_stats` output; its `kind` is `memory` or `file`, not a media Kind. |
| HTTP client | `HttpClient` | `http` | The one outbound client: compiled-in TLS roots, timeouts, a per-host interval (not for an Import source, on the person's own network), a Rate limit per Indexer, per Metadata source (TMDB included) and per Import source, an optional cached GET, and the fetch of a Download link with redirects followed by hand. `redact` marks an Indexer's values, then secret parameter names, in any text that may hold an address. Not a Download client. |
| Rate limit | `RateLimit`, `RateLimitKey` | `rate_limit`, `http.indexer_rate_limit`, `tmdb.rate_limit`, `skyhook.rate_limit`, `radarr_metadata.rate_limit` | How often Bowerbird may call one Indexer, TMDB, Skyhook, Radarr's metadata service, or an Import source (fixed, 30 a second): `per_minute` on average, `burst` at once, and an optional Daily quota. Kept by the HTTP client; an Indexer's is also written ahead to `indexer_rate_limit` (`RateLimitStore`, `RateLimitState`), so a restart never grants a fresh burst. A 429 or Retry-After pauses that service, and for a Metadata source (`RateLimitKey::Metadata`, TMDB included) a 5xx does too. Not the per-host interval. |
| Fixture | `Fixture` | `fixture` | A recorded external response, replayed in tests and `indexer_test`. TMDB's are recorded from the real service by `bowerbird-tmdb`'s `record` test and served back by the TMDB Stub under the same names. Skyhook's and Radarr's metadata service's were recorded once by hand (each crate's `tests/fixtures/recorded/README.md`) and are built into the Stubs. An Indexer script's are Site responses with what `parse` must yield, in `scripts/<id>/fixtures/`. |
| Shadow mode | `EngineSettings::shadow` | `engine.shadow`, `shadow` | Decide and log, never grab. Fixed per Job when it starts. |
| Shadow run | | | Running Bowerbird in shadow mode on a real library beside Sonarr and Radarr, to judge its choices before it fetches anything. The procedure: docs/shadow-run.md. |
| Cutover | | | Handing fetching over from Sonarr and Radarr to Bowerbird: one item at a time by a Live Want, then all at once by turning shadow mode off. The procedure: docs/shadow-run.md. |
| Live Want | `Want::live` | `live`, `want_live` | A Want marked to run for real while shadow mode is on: its Jobs grab and place. Set or cleared with `want_live` (`want_changed`). Meaningless with shadow mode off. |
| Would take | `WouldTake`, `Want::would_take`, `WouldTakeSummary`, `WouldTakeTotal` | `would_take`, `would_take_list`, `by_level`, `by_indexer` | What a shadowed Job's Decide chose for the Parts it holds: Release name, Level, Quality, when, recorded when a collecting Job chooses. Kept on each Part until a file is recorded for it, its Want ends or goes live, or the process starts with shadow mode off; while shadow mode applies it stands for the Part's file. `want_get` and `title_get` list a Title's, one entry per decision with its `part_ids`; `title_get`'s include upgrades of files on disk. The Job keeps its own copy until retention prunes the Job: `would_take_list` reads a whole Shadow run from those (`since`, a page at a time), each a `WouldTakeSummary` with its Title, Indexer and size, and totals by Level and by Indexer (`WouldTakeTotal`: `jobs`, `bytes`). |
| Client category | | `qbittorrent.category` | The label a Download client files Bowerbird's Downloads under, so they list apart from the rest. Not a Newznab Category. |
| Path mapping | `PathMapping` | `path_mappings`, `local` | A prefix swap between Bowerbird's paths (`local`) and the same place as an outside service sees it: a Download client's (`client`) or Jellyfin's (`jellyfin`). The first match wins. |

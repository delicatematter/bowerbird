# Wants

This doc says how Wants, Titles, Parts and Warnings are stored, how a Want's state is worked out, why the big list reads are built as they are, and what is deleted with age. Read it before you change `bowerbird-wants`, a Want's state word, a page read that touches every Title, or pruning. Without it, a page easily gets ten times slower, a stored word goes stale, or something still needed is deleted. What a Want, a Title and a Part are is in [model.md](model.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/wants-dark.svg">
  <img src="../diagrams/wants-light.svg" alt="A Want's state is worked out at each read. The store gives its Scope, Parts, Jobs and Downloads. A page's read adds what only the running program knows: Trackers, Media paths, Probes and how each file measures against its Profile. The first state that holds is the word on the page. Events and the engine get the word from the stored facts alone.">
</picture>

Almost nothing about a Want's state is stored. The store holds facts, and each read works out the word from them. A page's read adds facts from Config and the running program. An Event keeps only the word the stored facts give, since the others go stale. The cost is work at each read, so several entries below keep that work small.

Timings are from a release build, the median of 9 runs, on stores of about 5,000 Titles, 50,000 Parts and 60,000 files unless an entry says otherwise.

## The crate and its records

### Titles, Parts, Wants and Warnings have their own crate
**Chose:** `bowerbird-wants` holds their tables, reads, writes and operations, with Tags, the gauges and Retention. It sits above the store and below library, metadata, import and the engine. The store keeps the connection, the open checks and the event log.
**Over:** keeping them in the store crate; putting them in the engine, which acts on them most.
**Because:** library, metadata, import and the engine all write Wants, so the domain must sit below all of them. The cost: `title_create` cannot reach a Metadata source or the engine, so `AskAgainOf`, `MatchAtOf` and `Served` cross in as functions.
**Revisit if:** one area becomes the only writer of Wants.

### A served type with computed fields has a Record beside it
**Chose:** `TitleRecord` beside `Title`, `PartRecord` beside `Part`, `WantRecord` beside `Want`, `WarningRecord` beside `Warning`.
**Over:** storing the served type.
**Because:** each served type computes something. `Title::removed` and its visible `tags` come from `removed_at` and each Tag's origin. `Part` must stay `Eq`, and its Download progress holds a float. `Want` embeds its Title and progress; `Warning` its Title, Parts and answers.
**Revisit if:** a served type stops computing anything.

## A Want's Scope over time

### Re-scoping reads the library's `media_file`
**Chose:** `want::apply_scope` queries `media_file` to tell a skipped Part with a file (`available`) from one without.
**Over:** passing the answer in; a column on `part`.
**Because:** one `EXISTS` is simpler, and the binary always creates the library area's tables.
**Revisit if:** the wants area must run without the library area.

### A merged-in Part takes the Want's Scope, but never back on
**Chose:** a Part a match or Refresh merges in from another Title resolves under the Want's Scope as an existing Part, counted `Before`. A held one outside the Scope reads `skipped`, its file kept. A `skipped` one with no live file stays `skipped` when its file is gone or the source does not list it.
**Over:** keeping the moved Part's state; resolving every moved Part, as `apply_scope` does.
**Because:** a kept state left the Want blind to episodes it asked for, and upgraded held ones it did not. A file that is gone had its `file_gone` answered, or the merge would have been refused, so `missing` would undo a person's answer. An unlisted episode is never searched (BEHAVIORS 6.3).
**Revisit if:** a person can skip a single Part by hand; that needs a stored mark.

### A held Part outside the Scope is stored `skipped` and read `available`
**Chose:** the stored state is the Want's: a held Part outside its Scope is `skipped`. The Library's reads (`title_read`, `title_list`'s counts, the episodes gauge) take a `skipped` Part with a live file as `available`.
**Over:** storing it `available` and checking the Scope wherever a Want reads its Parts.
**Because:** every Want reader already ignores `skipped` ([model.md](model.md#scope-is-stored-as-part-states)). The Library reads Part state in only three places: two through `held_state`, and the gauge, which repeats it in SQL. A cancel (`let_go`) stores a held Part `available`; that difference is intended.
**Revisit if:** another Library read of Part state appears.

### A canceled Want keeps the Scope it had on its record
**Chose:** a cancel writes the Scope before it to `WantRecord::canceled_scope`, which `title_read` serves as `ask_again`.
**Over:** reading the newest `want_added` or `want_rescoped` Event with a Scope.
**Because:** Retention prunes the Event log, so the way back would depend on the Want's age.
**Revisit if:** a Want needs more of its past Scopes than the last one.

### A Want records that its Scope came from what its Title held
**Chose:** a `held_scope` flag on the stored Want, set by `ask_held_in` (BEHAVIORS 2.11, Adopted Profile) and first start, and cleared by a Scope set whole.
**Over:** reading who set the Scope from the Event log.
**Because:** the Event log is pruned. A Want stored by an older build lacks the flag and reads as a person's Scope, so BEHAVIORS 4.4 holds as it was for those Wants.

### A Want records that files found on disk made it
**Chose:** a `from_disk` flag, set by `library_adopt` and cleared by any other change of the Scope. Another folder of the show then adds its seasons (`widen_from_disk`).
**Over:** one call that imports every row; adding the seasons to any Want.
**Because:** each row is a call and a transaction of its own, and nothing else in the store tells the first folder's Want from one a person made.

### A season wanted in part is kept by its Parts' states
**Chose:** `change_seasons` names the Parts of the seasons it does not change that are not `skipped`, and `apply_scope` leaves them.
**Over:** storing single episodes in the Scope.
**Because:** a Want is asked for by whole seasons, and which episodes joined by `future` is already in their states. The cost: a held episode an older build's scan put under the Want counts as wanted too.

## The state word

### No Tracker, Read-only, No place and file quality are served, never logged
**Chose:** every Want read fills the facts the store holds: stuck Downloads and the client Warning. The reads for a page add what `want::Served` brings in from Config, the Probes and the engine's file judging, through `want::with_state`. Those reads are `title_list_wanted`, `title_create`, `title_list`, `title_read`, `metadata_search`, `metadata_lookup`, and `warning_list` and `warning_get` for `title_want`. Events keep the stored word.
**Over:** filling them in `want::get`, which every Event and the engine also read.
**Because:** the wants crate cannot see Trackers, Media paths, Probes or measured files, and only pages need these words. None of them changes a Part, so a logged word would go stale when Config or a Probe changes. The cost: a Library page of 60 held Titles takes 83 ms, against 75 ms when the files are not judged. Each Profile is compiled once a call (`want::JudgedOf` takes every Title at once).
**Revisit if:** a reader of the log needs the word to say why nothing happens.

### A running upgrade shows in the word, not in the counts
**Chose:** a held file's running upgrade reaches `WantState::of` as `WantFacts::upgrades`, read from its Job's Stage. Its Part stays counted as held, so `fulfill` and `title_list_wanted`'s filter keep the Want done.
**Over:** counting the Part as downloading in `WantProgress`.
**Because:** a done Want shows the working word while its upgrade runs, then Done again. Counting the Part would reopen the Want and log `want_changed` and `want_fulfilled` for every upgrade. `WantProgress` is also stored in Events and served.
**Revisit if:** a page needs the number of files being upgraded.

### A Download in error reads Error before Client down
**Chose:** a Part whose Download the client stopped on its own error counts as `error`, and `WantState::of` reads Error before Client down.
**Over:** Client down first, as for every other running Part.
**Because:** when the client comes back, that Download is still in error, so Error is the word that still holds. Client down reads only a `client_unavailable` not in Client state `error`: that client answers, and every other Want keeps its Download's word. The cost: while the client is truly down, a Download stored in error keeps reading Error.
**Revisit if:** the client coming back clears a Download stored in error.

### Matched is read, not stored: a Title with no id is never matched
**Chose:** every read of a match (`Want::matched`, `matched_want!`, `matched_title!`) also asks for an id. A stored `matched_at` or `metadata_at` on a Title with none is left as written and not trusted.
**Over:** a sweep at start that clears `matched_at` on those Wants.
**Because:** older builds left that shape, and so does a match whose ids stay with a Title it is kept apart from. Reading the id needs no rewrite of stored records. Such a Want may keep Parts from that match, so the search reads (`missing`, `available`, `available_done`) ask for the match themselves.
**Revisit if:** a new read of `matched_at` skips the macros, or a fourth id source arrives: `has_id!` and `ExternalIds::is_empty` list the sources apart and must change together.

### Best seen is read from the last search, not kept
**Chose:** `best_seen` is the `best` of the `missed` a Want already serves, per season with nothing held. Its Trackers come from that Job's `rule chain` steps. `last_attempt` reads its word from the newest Job not canceled, or from the `match_attempt` row while unmatched.
**Over:** a stored best per Part; the Feed rejects, which keep Releases but no verdict.
**Because:** the store already keeps every fact. The cost: past `pruning.keep_jobs` a Part's latest Job loses its `rule chain` steps, so the Trackers read empty while the rest stays.
**Revisit if:** a missing film's latest Job is often older than `pruning.keep_jobs`.

### A last search is dated when the Trackers were asked
**Chose:** a matched Want's `last_attempt.at` is its `searched_at`. Only a first search not sent yet reads its Job's `updated_at`.
**Over:** the newest Job's `updated_at`.
**Because:** `updated_at` moves until the Job ends, so one page showed when a search failed and another when it began. The cost: the time is any Part's newest search, even a skipped Part's or a canceled Job's, while the word is the newest Job not canceled. The two can come from different Jobs.
**Revisit if:** a card's word does not fit its time.

### The next search is foreseen at each read
**Chose:** `Engine::search_starts` runs the search pacer forward, and reads when the queued staggered searches start (`missing_starts`), from now on each `title_list_wanted` and `title_read`. A season of one state counts as one search. It judges the held files of open Wants, and of done ones for a file off target.
**Over:** the time a Part becomes due; a stored schedule.
**Because:** at one search a minute a queue of hundreds takes hours, so a due time alone reads "now" long before the search. A stored time goes stale with every search and setting.
**Revisit if:** the Wants page gets slow, or a Tracker without a Feed is common.

## Reads over the whole Library

### A Part's state is read from expression indexes; joins to files start at the Part
**Chose:** `part_title_state` and `part_state` on `json_extract(body, '$.state')`, and `part CROSS JOIN media_file` where a Title's files are looked up.
**Over:** a `state` column; no index.
**Because:** the gauges took 58 ms reading every Part's body and 32 ms with the indexes. Without `CROSS JOIN`, SQLite starts from `media_file_live_media_path` and walks every live file for each Title: a filter by Media path took 72 s, and 28 ms with it. [`query_plans.rs`](../../crates/bowerbird/src/query_plans.rs) checks the plan of each page, a scrape and a search on a store of one Title. Nothing runs ANALYZE, so SQLite plans from default estimates and a small store plans as a full one.
**Revisit if:** EXPLAIN QUERY PLAN shows a hot `part` query reading the body.

### The name, year and added sorts use no index
**Chose:** `title_list` sorts by name and by `year` on `json_extract`, and by `added` on the newest arrival of the Title's live files, which `media_file_live_arrived` holds ([store.md](store.md)). A file's row keeps its arrival as `arrived_at`: its time on disk, or the date Radarr or Sonarr gives. A file placed or put in another's place takes over that one's.
**Over:** the Title's first media file id, which was the order the files were recorded in, so an import's order decided it; the file's time on disk alone, which some setups change to the film's release date; an expression index for the year.
**Because:** a person reads Recently added as what came in last. `added_at` stays when Bowerbird recorded the file, which Compare and seeding read. An upgrade brings nothing new, so it does not put a Title first. The cost: an upgrade an older version made counts from the upgrade.
**Revisit if:** a first page passes 50 ms.

### The size sort reads a liveness index
**Chose:** `media_file_live_bytes` holds live files by Part with resolution, Media path, path and bytes. A Title's `bytes` and its lowest resolution come from the index alone. `bytes` counts distinct Media path and path, so a file of several episodes counts once.
**Over:** reading each file's body.
**Because:** the first page by size took 70 ms reading bodies and 43 ms with the index; the other first pages did not change. The cost: one more index entry per file written.
**Revisit if:** the first page by size passes 50 ms.

### The Complete filter counts in Rust
**Chose:** `complete` binds the Titles `PartCounts::complete` calls short, counted over every Title with a Part not `available`.
**Over:** the out-day rule written again in SQL.
**Because:** whether a Part is out depends on its dates, the later episodes of its season and today (`part::is_out`). A second copy in SQL made the filter and the card disagree. The cost: at 5,000 shows of 10 Parts, half with an unheld aired episode, `titles` takes 66 to 74 ms with the filter on and 12 ms off, and `title_list` reads it twice.
**Revisit if:** a first page with `complete` set passes 150 ms.

### Titles by Profile are counted from the body
**Chose:** `want::titles_by_profile` groups `title` on `json_extract(body, '$.profile_id')` with no index.
**Over:** an expression index on the Profile.
**Because:** at 5,000 Titles of 1.7 KB bodies the count takes 7.5 ms, once per `profile_list`. An index would be written on every Title change to save that.
**Revisit if:** `profile_list` is read on a hot path or the count passes 50 ms.

### `title_list_wanted` works out every listed Want's state before paging
**Chose:** read every Want whose name matches, done and canceled ones too, work out each state in Rust, then filter, count, sort and page.
**Over:** a coarse state rank in SQL with `LIMIT`; reading done Wants only when `states` names Done and counting them from `done_at`.
**Because:** the state needs facts SQL cannot see: Trackers, Probes, file quality. A fulfilled Want is `off_target` or `available` by its files' sizes, so a count from `done_at` would disagree with the rows. The cost: every call judges the files of the whole Library, as the next search's forecast already does.
**Revisit if:** the Wants page gets slow on a large library.

### A page reads each row's files once; only the first page places the whole library
**Chose:** a `title_list` request reads each row's files once (`PageFiles`), and both judging and `held_rates` use that read. Every Title the filter matches is placed only for the first page's `media_paths` and `all`, or to filter by `media_path_id`. Other pages place only their rows and serve no counts. The Library asks with `counts: false`, since it counts its tabs from the rows.
**Over:** counts on every page.
**Because:** a whole read of about 5,000 Titles takes under half the time it did.
**Revisit if:** a caller needs the counts on a later page.

### A page works out its rows' states and counts in reads of the whole page
**Chose:** a `title_list` page decodes its rows' Parts once (`PageParts`), for its Wants' states, its counts and judging. Their files, Lookings, `file_gone` Warnings, running upgrades and Media paths are each one statement for the page (`UnplaceableOf`). While the kept Parts, files or judged library ([store.md](store.md)) are up to date, the page takes them from there; it never waits for them to be read anew. The judged library also holds each Want's Title and its `TitleFigures` (Media paths, newest arrival, size, resolution, files not found), so a page then walks no Title's files: a few hundred Titles took 38 ms before and 21 after. A held file's name is parsed only when its audio tracks do not state its languages.
**Over:** reads per Title, with each Part decoded three times.
**Because:** a page then runs as many statements for 500 rows as for 2. On a store of 650 Titles (450 shows of 60 to 150 episodes, 45,000 files), the whole Library read went from about 1 s to 0.55 s, and a 500-row page from 0.75 s to 0.38 s. What is left is mostly judging each held file by its Profile, about 130 ms of a 500-row page of shows, which no statement can do. A page's cost follows its Parts and files, so a page of long shows costs far more than one of films.
**Revisit if:** judging passes half of a page's time.

### A row's Wants better is judged with its page; only the filter judges the library
**Chose:** `want::titles` reads each row's `wants_better` from its Want's progress, which `with_state` already judged, and judges only the page's Titles with no Want. Only the `wants_better` filter judges the whole library.
**Over:** one whole-library set carried across the pages of a read.
**Because:** nothing outlives a request, so nothing goes stale after a save. A read page by page judges each Title once.
**Revisit if:** another page reads the `wants_better` filter page by page.

### A page's total is counted by its own walk of the filter
**Chose:** the page statement counts the matching Titles with `count(*) OVER ()`, so `total` comes on every page without a second walk. Only an empty page past the end counts on its own.
**Over:** a total on the first page only, as `media_paths` is.
**Because:** `total` is on every `Page` and ends the read through `next_offset`. A separate count cost 7 to 8 ms a page. The page statement's own sort, 40 to 55 ms on every page, is now the cost.
**Revisit if:** that sort is made cheap and the count shows again.

## Deleting old rows

What goes, daily unless said. A setting of `0s` keeps for ever.

| What | Goes | Never |
|---|---|---|
| Events | after `pruning.keep_activity` (`365d`) | the newest; one naming an open Want, open Warning or a Refusal's Job; any from the lowest Sink cursor on |
| Finished Jobs, with their Parts and steps | after `pruning.keep_jobs` (`90d`) | running, seeding or seeding out; of a Title with an open Want or Warning; refused; with a placing file; a Part's latest |
| A Part's latest Job's judged-Release steps | after `pruning.keep_jobs` | its search, choose, download client, placer, refuse and guard steps |
| Seen Release ids | at each Feed poll, after 14 days | |
| Feed rejects | after 14 days; past 200 for a Title, the oldest at once | |
| Reports sent (Feedback) | after `pruning.keep_activity` | |
| Schedule runs | at each run of that Schedule, past the newest 10 | |
| Metadata text of removed shows and in Events | after 150 days, whatever the settings say | |
| Metadata text of any other Title | 180 days after its last refresh, whatever the settings say: TMDB's terms cap it | |

### Retention runs apart from the Engine
**Chose:** `Retention::prune`, run by the `pruning` Schedule ([schedules.md](schedules.md)) in its own task, in batches of 500 rows.
**Over:** a step in the Engine's worker.
**Because:** a long prune never holds up Jobs.

### Retention reads other areas' tables
**Chose:** `retention` deletes from `job`, `job_part` and `step_result`, and checks `refusal` and `sink_cursor`, directly. A Sink cursor's Event cannot go, since only Events before the lowest one do, so no foreign key is needed.
**Over:** each area pruning its own tables.
**Because:** what may go depends on Wants, Warnings, Refusals and Sinks together, so one place keeps the rules side by side. Each Part's latest Job stays, since the worker's search schedule reads it. Tests create the other areas' tables from their SQL by path.
**Revisit if:** an area's tables change shape often; then each area exports its own prune, as the engine does for `release_seen` (feed.rs).

### A Part's latest Job loses its judged Releases
**Chose:** past `pruning.keep_jobs`, a Job kept as a Part's latest loses its `rule chain` step per Release and Tracker. The other steps stay.
**Over:** keeping them, about 50 MB a year at 5,000 Titles that no age ever pruned; deleting the Job.
**Because:** once a Job ended, only the Job story's Seen table and `compare_list` read those steps. The choose step still names the Release taken and counts those judged. `missed` reads that step, `release_explain` judges the Releases it is given, and `refusal::back_to_work` reads a stopped Job, which stays whole. At 50,000 Jobs of 17 steps and 200,000 Events, the first run took 6.7 s and a day's run after it 150 ms.
**Revisit if:** something needs an old Job's judgments.

### Retention logs one Event a day at most
**Chose:** the Schedule logs `history_pruned` only when an Event or a Job went, never `schedule_ran`. Trimming alone logs nothing. The run's outcome counts it and names a Sink holding Events past `pruning.keep_activity`.
**Over:** hourly runs that log both Events each time.
**Because:** two Events an hour to say a handful went filled the log they pruned. A Sink that never catches up keeps the whole log, and its outcome is where someone looking at the Schedule sees it.
**Revisit if:** a Sink holding the log needs a Warning.

## What Compare reads

### A Feed reject keeps the Release, not its verdict, save what it cannot work out later
**Chose:** `feed_reject` keeps a Feed Release that Decide turned down for a Title with an open Want: its Tracker, name, size, seeders and links, in Active and in Shadow. It also keeps one from a Tracker not used for the Title, flagged `passed_over`, and one naming an episode the source did not list at the poll, flagged `not_listed`. One for a Title whose Media path was not loaded is flagged `not_loaded`.
**Over:** keeping nothing, so Compare reads a Release Bowerbird saw as never seen; keeping the Rule's verdict too.
**Because:** Compare asks why Bowerbird passed on what Sonarr or Radarr took, and `release_explain` can answer that again from the Release. A stored verdict would go stale. The flags are facts it cannot work out later. A row is about 500 bytes with its index. A busy Feed shows about 860 Releases a day (from a recorded page of 100 in 2.8 hours), so at most about 430 KB a day per Tracker. The cap of 200 holds one page's 16 Releases of one show from three Trackers four times over.
**Revisit if:** a busy Title keeps hitting the cap, Compare needs the verdict as it was at the poll, or a person changes `search_for` and Compare misreads a kept `passed_over`.

### Compare reads other areas' tables
**Chose:** `compare_list` reads `want`, `part`, `title`, `refusal`, `job`, `job_part` and `step_result` directly. It depends on these engine fields: a Job's `state`, `stage`, `choose_at` and `release.name`, and a step's `step = 'rule chain'`, `outcome`, `reason` and `release_name`.
**Over:** a reader exported by the engine or by this crate.
**Because:** it reads each table once for all rows. The one engine reader it calls is `looks_for_better`, for the held-file rule it must not repeat ([compare.md](compare.md)).
**Revisit if:** those fields change shape.

## Older stores

### Removed Kinds are rewritten in SQL at open, read as show in the log
**Chose:** each open turns a Title of the removed Kind `daily_show` or `anime` into `show` with the Tag `daily` or `anime` as `added` (over `removed` too), and the same Kinds in `match_attempt`'s candidates into `show`. The log keeps what it logged: every Event read takes such a Title in `title`, `want.title` or `warning.title` as `show` with the Tag.
**Over:** an alias on `Kind`; rewriting the log; the rule in config.md, [A removed key or a renamed kind is rewritten once, before load](config.md#a-removed-key-or-a-renamed-kind-is-rewritten-once-before-load).
**Because:** `refreshed_shows`, `title_list`'s `kinds`, the gauges and `match_attempt` read `$.kind` in SQL, which an alias never reaches. An alias would also let every input take the old words again. The log is history, so it is read, not rewritten ([store.md](store.md#cancelled-is-rewritten-as-canceled-at-open-the-log-too) says why that rename differs). The Tag is `added` because no Tag rule gives it from the Kind.
**Revisit if:** no kept store or Event log can still hold the removed Kinds.

### An older store's Titles get their one Want at open
**Chose:** each open runs `first_start` in the same transaction as the Kind rewrite. The removed `follow` key on a Title body marks what it has yet to handle; the rules are in `first_start`. It logs `want_added`, and `fulfill` may log `want_fulfilled` or `reopened`, but it publishes nothing: nothing listens yet.
**Over:** a call from the binary after Config loads; a marker row saying the pass ran.
**Because:** no rule needs a Profile from Config, and running at open means nothing can write a Title first and drop the key. A Title with a Profile, no held file and no `follow` gets a canceled Want, not a missing one, so nothing is downloaded that nobody asked for again.
**Revisit if:** no kept store can still hold `follow`.

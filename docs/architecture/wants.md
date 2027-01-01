# Wants

This doc says how wants, titles, parts and warnings are stored, how a want's state is worked out, why the big list reads are built as they are, and what is deleted with age. Read it before you change `bowerbird-wants`, a want's state word, a page read that touches every title, or pruning. Without it, a page easily gets ten times slower, a stored word goes stale, or something still needed is deleted. What a want, a title and a part are is in [model.md](model.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/wants-dark.svg">
  <img src="../diagrams/wants-light.svg" alt="A want's state is worked out at each read. The store gives its scope, parts, jobs and downloads. A page's read adds what only the running program knows: trackers, media paths, probes and how each file measures against its profile. The first state that holds is the word on the page. Events and the engine get the word from the stored facts alone.">
</picture>

Almost nothing about a want's state is stored. The store holds facts, and each read works out the word from them. A page's read adds facts from config and the running program. An event keeps only the word the stored facts give, since the others go stale. The cost is work at each read, so several entries below keep that work small.

Timings are from a release build, the median of 9 runs, on stores of about 5,000 titles, 50,000 parts and 60,000 files unless an entry says otherwise.

## The crate and its records

### Titles, parts, wants and warnings have their own crate
**Chose:** `bowerbird-wants` holds their tables, reads, writes and operations, with tags, the gauges and retention. It sits above the store and below library, metadata, import and the engine. The store keeps the connection, the open checks and the event log.
**Over:** keeping them in the store crate; putting them in the engine, which acts on them most.
**Because:** library, metadata, import and the engine all write wants, so the domain must sit below all of them. The cost: `title_create` cannot reach a metadata source or the engine, so `AskAgainOf`, `MatchAtOf` and `Served` cross in as functions.
**Revisit if:** one area becomes the only writer of wants.

### A served type with computed fields has a record beside it
**Chose:** `TitleRecord` beside `Title`, `PartRecord` beside `Part`, `WantRecord` beside `Want`, `WarningRecord` beside `Warning`.
**Over:** storing the served type.
**Because:** each served type computes something. `Title::removed` and its visible `tags` come from `removed_at` and each tag's origin. `Part` must stay `Eq`, and its download progress holds a float. `Want` embeds its title and progress; `Warning` its title, parts and answers.
**Revisit if:** a served type stops computing anything.

## A want's scope over time

### Re-scoping reads the library's `media_file`
**Chose:** `want::apply_scope` queries `media_file` to tell a skipped part with a file (`available`) from one without.
**Over:** passing the answer in; a column on `part`.
**Because:** one `EXISTS` is simpler, and the binary always creates the library area's tables.
**Revisit if:** the wants area must run without the library area.

### A merged-in part takes the want's scope, but never back on
**Chose:** a part a match or refresh merges in from another title resolves under the want's scope as an existing part, counted `Before`. A held one outside the scope reads `skipped`, its file kept. A `skipped` one with no live file stays `skipped` when its file is gone or the source does not list it.
**Over:** keeping the moved part's state; resolving every moved part, as `apply_scope` does.
**Because:** a kept state left the want blind to episodes it asked for, and upgraded held ones it did not. A file that is gone had its `file_gone` answered, or the merge would have been refused, so `missing` would undo a person's answer. An unlisted episode is never searched (BEHAVIORS 6.3).
**Revisit if:** a person can skip a single part by hand; that needs a stored mark.

### A held part outside the scope is stored `skipped` and read `available`
**Chose:** the stored state is the want's: a held part outside its scope is `skipped`. The library's reads (`title_read`, `title_list`'s counts, the episodes gauge) take a `skipped` part with a live file as `available`.
**Over:** storing it `available` and checking the scope wherever a want reads its parts.
**Because:** every want reader already ignores `skipped` ([model.md](model.md#scope-is-stored-as-part-states)). The library reads part state in only three places: two through `held_state`, and the gauge, which repeats it in SQL. A cancel (`let_go`) stores a held part `available`; that difference is intended.
**Revisit if:** another library read of part state appears.

### A canceled want keeps the scope it had on its record
**Chose:** a cancel writes the scope before it to `WantRecord::canceled_scope`, which `title_read` serves as `ask_again`.
**Over:** reading the newest `title.requested` or `title.scope_updated` event with a scope.
**Because:** retention prunes the event log, so the way back would depend on the want's age.
**Revisit if:** a want needs more of its past scopes than the last one.

### A want records that its scope came from what its title held
**Chose:** a `held_scope` flag on the stored want, set by `ask_held_in` (BEHAVIORS 2.11, Adopted profile) and first start, and cleared by a scope set whole.
**Over:** reading who set the scope from the event log.
**Because:** the event log is pruned. A want stored by an older build lacks the flag and reads as a person's scope, so BEHAVIORS 4.4 holds as it was for those wants.

### A want records that files found on disk made it
**Chose:** a `from_disk` flag, set by `library_adopt` and cleared by any other change of the scope. Another folder of the show then adds its seasons (`widen_from_disk`).
**Over:** one call that imports every row; adding the seasons to any want.
**Because:** each row is a call and a transaction of its own, and nothing else in the store tells the first folder's want from one a person made.

### A season wanted in part is kept by its parts' states
**Chose:** `change_seasons` names the parts of the seasons it does not change that are not `skipped`, and `apply_scope` leaves them.
**Over:** storing single episodes in the scope.
**Because:** a want is asked for by whole seasons, and which episodes joined by `future` is already in their states. The cost: a held episode an older build's scan put under the want counts as wanted too.

## The state word

### No tracker, Read-only, No place and file quality are served, never logged
**Chose:** every want read fills the facts the store holds: stuck downloads and the client warning. The reads for a page add what `want::Served` brings in from config, the probes and the engine's file judging, through `want::with_state`. Those reads are `title_list_wanted`, `title_create`, `title_list`, `title_read`, `metadata_search`, `metadata_lookup`, and `warning_list` and `warning_get` for `title_want`. Events keep the stored word.
**Over:** filling them in `want::get`, which every event and the engine also read.
**Because:** the wants crate cannot see trackers, media paths, probes or measured files, and only pages need these words. None of them changes a part, so a logged word would go stale when config or a probe changes. The cost: a library page of 60 held titles takes 83 ms, against 75 ms when the files are not judged. Each profile is compiled once a call (`want::JudgedOf` takes every title at once).
**Revisit if:** a reader of the log needs the word to say why nothing happens.

### A running upgrade shows in the word, not in the counts
**Chose:** a held file's running upgrade reaches `WantState::of` as `WantFacts::upgrades`, read from its job's stage. Its part stays counted as held, so `fulfill` and `title_list_wanted`'s filter keep the want done.
**Over:** counting the part as downloading in `WantProgress`.
**Because:** a done want shows the working word while its upgrade runs, then Done again. Counting the part would reopen the want and log `title.reopened` and `title.completed` for every upgrade. `WantProgress` is also stored in events and served.
**Revisit if:** a page needs the number of files being upgraded.

### A download in error reads Error before Client down
**Chose:** a part whose download the client stopped on its own error counts as `error`, and `WantState::of` reads Error before Client down.
**Over:** Client down first, as for every other running part.
**Because:** when the client comes back, that download is still in error, so Error is the word that still holds. Client down reads only a `client_unavailable` not in client state `error`: that client answers, and every other want keeps its download's word. The cost: while the client is truly down, a download stored in error keeps reading Error.
**Revisit if:** the client coming back clears a download stored in error.

### Matched is read, not stored: a title with no id is never matched
**Chose:** every read of a match (`Want::matched`, `matched_want!`, `matched_title!`) also asks for an id. A stored `matched_at` or `metadata_at` on a title with none is left as written and not trusted.
**Over:** a sweep at start that clears `matched_at` on those wants.
**Because:** older builds left that shape, and so does a match whose ids stay with a title it is kept apart from. Reading the id needs no rewrite of stored records. Such a want may keep parts from that match, so the search reads (`missing`, `available`, `available_done`) ask for the match themselves.
**Revisit if:** a new read of `matched_at` skips the macros, or a fourth id source arrives: `has_id!` and `ExternalIds::is_empty` list the sources apart and must change together.

### Best seen is read from the last search, not kept
**Chose:** `best_seen` is the `best` of the `missed` a want already serves, per season with nothing held. Its trackers come from that job's `rule chain` steps. `last_attempt` reads its word from the newest job not canceled, or from the `match_attempt` row while unmatched.
**Over:** a stored best per part; the feed rejects, which keep releases but no verdict.
**Because:** the store already keeps every fact. The cost: past `pruning.keep_jobs` a part's latest job loses its `rule chain` steps, so the trackers read empty while the rest stays.
**Revisit if:** a missing film's latest job is often older than `pruning.keep_jobs`.

### A last search is dated when the trackers were asked
**Chose:** a matched want's `last_attempt.at` is its `searched_at`. Only a first search not sent yet reads its job's `updated_at`.
**Over:** the newest job's `updated_at`.
**Because:** `updated_at` moves until the job ends, so one page showed when a search failed and another when it began. The cost: the time is any part's newest search, even a skipped part's or a canceled job's, while the word is the newest job not canceled. The two can come from different jobs.
**Revisit if:** a card's word does not fit its time.

### The next search is foreseen at each read
**Chose:** `Engine::search_starts` runs the search pacer forward, and reads when the queued staggered and waiting searches start (`task::search_starts`), from now on each `title_list_wanted` and `title_read`. A season of one state counts as one search. It judges the held files of open wants, and of done ones for a file off target.
**Over:** the time a part becomes due; a stored schedule.
**Because:** what nobody asked for starts at one search a minute, so a queue of hundreds takes hours and a due time alone reads "now" long before the search. A stored time goes stale with every search and setting.
**Revisit if:** the Wants page gets slow, or a tracker without a feed is common.

## Reads over the whole library

### A part's state is read from expression indexes; joins to files start at the part
**Chose:** `part_title_state` and `part_state` on `json_extract(body, '$.state')`, and `part CROSS JOIN media_file` where a title's files are looked up.
**Over:** a `state` column; no index.
**Because:** the gauges took 58 ms reading every part's body and 32 ms with the indexes. Without `CROSS JOIN`, SQLite starts from `media_file_live_media_path` and walks every live file for each title: a filter by media path took 72 s, and 28 ms with it. [`query_plans.rs`](../../crates/bowerbird/src/query_plans.rs) checks the plan of each page, a scrape and a search on a store of one title. Nothing runs ANALYZE, so SQLite plans from default estimates and a small store plans as a full one.
**Revisit if:** EXPLAIN QUERY PLAN shows a hot `part` query reading the body.

### The name, year and added sorts use no index
**Chose:** `title_list` sorts by name and by `year` on `json_extract`, and by `added` on the newest arrival of the title's live files, which `media_file_live_arrived` holds ([store.md](store.md)). A file's row keeps its arrival as `arrived_at`: its time on disk, or the date Radarr or Sonarr gives. A file placed or put in another's place takes over that one's.
**Over:** the title's first media file id, which was the order the files were recorded in, so an import's order decided it; the file's time on disk alone, which some setups change to the film's release date; an expression index for the year.
**Because:** a person reads Recently added as what came in last. `added_at` stays when Bowerbird recorded the file, which Compare and seeding read. An upgrade brings nothing new, so it does not put a title first. The cost: an upgrade an older version made counts from the upgrade.
**Revisit if:** a first page passes 50 ms.

### The size sort reads a liveness index
**Chose:** `media_file_live_bytes` holds live files by part with resolution, media path, path and bytes. A title's `bytes` and its lowest resolution come from the index alone. `bytes` counts distinct media path and path, so a file of several episodes counts once.
**Over:** reading each file's body.
**Because:** the first page by size took 70 ms reading bodies and 43 ms with the index; the other first pages did not change. The cost: one more index entry per file written.
**Revisit if:** the first page by size passes 50 ms.

### The Complete filter counts in Rust
**Chose:** `complete` binds the titles `PartCounts::complete` calls short, counted over every title with a part not `available`.
**Over:** the out-day rule written again in SQL.
**Because:** whether a part is out depends on its dates, the later episodes of its season and today (`part::is_out`). A second copy in SQL made the filter and the card disagree. The cost: at 5,000 shows of 10 parts, half with an unheld aired episode, `titles` takes 66 to 74 ms with the filter on and 12 ms off, and `title_list` reads it twice.
**Revisit if:** a first page with `complete` set passes 150 ms.

### Titles by profile are counted from the body
**Chose:** `want::titles_by_profile` groups `title` on `json_extract(body, '$.profile_id')` with no index.
**Over:** an expression index on the profile.
**Because:** at 5,000 titles of 1.7 KB bodies the count takes 7.5 ms, once per `profile_list`. An index would be written on every title change to save that.
**Revisit if:** `profile_list` is read on a hot path or the count passes 50 ms.

### `title_list_wanted` works out every listed want's state before paging
**Chose:** read every want whose name matches, done and canceled ones too, work out each state in Rust, then filter, count, sort and page.
**Over:** a coarse state rank in SQL with `LIMIT`; reading done wants only when `states` names Done and counting them from `done_at`.
**Because:** the state needs facts SQL cannot see: trackers, probes, file quality. A fulfilled want is `off_target` or `available` by its files' sizes, so a count from `done_at` would disagree with the rows. The cost: every call judges the files of the whole library, as the next search's forecast already does.
**Revisit if:** the Wants page gets slow on a large library.

### A page reads each row's files once; only the first page places the whole library
**Chose:** a `title_list` request reads each row's files once (`PageFiles`), and both judging and `held_rates` use that read. Every title the filter matches is placed only for the first page's `media_paths` and `all`, or to filter by `media_path_id`. Other pages place only their rows and serve no counts. The library asks with `counts: false`, since it counts its tabs from the rows.
**Over:** counts on every page.
**Because:** a whole read of about 5,000 titles takes under half the time it did.
**Revisit if:** a caller needs the counts on a later page.

### A page works out its rows' states and counts in reads of the whole page
**Chose:** a `title_list` page decodes its rows' parts once (`PageParts`), for its wants' states, its counts and judging. Their files, lookings, `file_gone` warnings, running upgrades and media paths are each one statement for the page (`UnplaceableOf`). While the kept parts, files or judged library ([store.md](store.md)) are up to date, the page takes them from there; it never waits for them to be read anew. The judged library also holds each want's title and its `TitleFigures` (media paths, newest arrival, size, resolution, files not found), so a page then walks no title's files. A held file's name is parsed only when its audio tracks do not state its languages.
**Over:** reads per title, with each part decoded three times.
**Because:** a page then runs as many statements for 500 rows as for 2. On a store of 45,000 files a 500-row page takes 0.38 s, against 0.75 s with a read per title. About 130 ms of it is judging each held file by its profile, which no statement can do. A page's cost follows its parts and files, so a page of long shows costs far more than one of films.
**Revisit if:** judging passes half of a page's time.

### A row's Wants better is judged with its page; only the filter judges the library
**Chose:** `want::titles` reads each row's `wants_better` from its want's progress, which `with_state` already judged, and judges only the page's titles with no want. Only the `wants_better` filter judges the whole library.
**Over:** one whole-library set carried across the pages of a read.
**Because:** nothing outlives a request, so nothing goes stale after a save. A read page by page judges each title once.
**Revisit if:** another page reads the `wants_better` filter page by page.

### A page's total is counted by its own walk of the filter
**Chose:** the page statement counts the matching titles with `count(*) OVER ()`, so `total` comes on every page without a second walk. Only an empty page past the end counts on its own.
**Over:** a total on the first page only, as `media_paths` is.
**Because:** `total` is on every `Page` and ends the read through `next_offset`. A separate count cost 7 to 8 ms a page. The page statement's own sort, 40 to 55 ms on every page, is now the cost.
**Revisit if:** that sort is made cheap and the count shows again.

## Deleting old rows

What goes, daily unless said. A setting of `0s` keeps for ever.

| What | Goes | Never |
|---|---|---|
| Events | after `pruning.keep_activity` (`365d`) | the newest; one naming an open want, open warning or a refusal's job; any from the lowest sink cursor on |
| Finished jobs, with their parts and steps | after `pruning.keep_jobs` (`90d`) | running, seeding or seeding out; with a cross-seed's own folder; of a title with an open want or warning; refused; with a placing file; a part's latest |
| A part's latest job's judged-release steps | after `pruning.keep_jobs` | its search, choose, download client, placer, refuse and guard steps |
| Ended tasks | 30 days after they ended | queued or running; the first of a run in which one still waits |
| Seen release ids | at each feed poll, after 14 days | |
| Feed rejects | after 14 days; past 200 for a title, the oldest at once | |
| Reports sent (Feedback) | after `pruning.keep_activity` | |
| Sessions | once expired | |
| Tokens | `pruning.keep_activity` after they expire: Activity names their events from the row | |
| Schedule runs | at each run of that schedule, past the newest 10 | |
| Metadata text of removed shows and in events | after 150 days, whatever the settings say | |
| Metadata text of any other title | 181 days after its last refresh, whatever the settings say: TMDB's terms cap it | |

### Retention runs apart from the engine
**Chose:** `Retention::prune`, run by the `pruning` schedule ([schedules.md](schedules.md)) in its own task, in batches of 500 rows.
**Over:** a step in the engine's worker.
**Because:** a long prune never holds up jobs.

### Retention reads other areas' tables
**Chose:** `retention` deletes from `job`, `job_part` and `step_result`, and checks `refusal` and `sink_cursor`, directly. A sink cursor's event cannot go, since only events before the lowest one do, so no foreign key is needed.
**Over:** each area pruning its own tables.
**Because:** what may go depends on wants, warnings, refusals and sinks together, so one place keeps the rules side by side. Each part's latest job stays, since the worker's search schedule reads it. Tests create the other areas' tables from their SQL by path.
**Revisit if:** an area's tables change shape often; then each area exports its own prune, as the engine does for `release_seen` (feed.rs).

### A part's latest job loses its judged releases
**Chose:** past `pruning.keep_jobs`, a job kept as a part's latest loses its `rule chain` step per release and tracker. The other steps stay.
**Over:** keeping them, about 50 MB a year at 5,000 titles that no age ever pruned; deleting the job.
**Because:** once a job ended, only the job story's Seen table and `compare_list` read those steps. The choose step still names the release taken and counts those judged. `missed` reads that step, `release_explain` judges the releases it is given, and `refusal::back_to_work` reads a stopped job, which stays whole. At 50,000 jobs of 17 steps and 200,000 events, the first run took 6.7 s and a day's run after it 150 ms.
**Revisit if:** something needs an old job's judgments.

### Retention logs one event a day at most
**Chose:** the schedule logs `history.pruned` only when an event or a job went, never `schedule.ran`. Trimming alone logs nothing. The run's outcome counts it and names a sink holding events past `pruning.keep_activity`.
**Over:** hourly runs that log both events each time.
**Because:** two events an hour to say a handful went filled the log they pruned. A sink that never catches up keeps the whole log, and its outcome is where someone looking at the schedule sees it.
**Revisit if:** a sink holding the log needs a warning.

## What Compare reads

### A feed reject keeps the release, not its verdict, save what it cannot work out later
**Chose:** `feed_reject` keeps a feed release that `decide` turned down for a title with an open want: its tracker, name, size, seeders and links, in active and in shadow. It also keeps one from a tracker not used for the title, flagged `passed_over`, and one naming an episode the source did not list at the poll, flagged `not_listed`. One for a title whose media path was not loaded is flagged `not_loaded`.
**Over:** keeping nothing, so Compare reads a release Bowerbird saw as never seen; keeping the rule's verdict too.
**Because:** Compare asks why Bowerbird passed on what Sonarr or Radarr took, and `release_explain` can answer that again from the release. A stored verdict would go stale. The flags are facts it cannot work out later. A row is about 500 bytes with its index. A busy feed shows about 860 releases a day (from a recorded page of 100 in 2.8 hours), so at most about 430 KB a day per tracker. The cap of 200 holds one page's 16 releases of one show from three trackers four times over.
**Revisit if:** a busy title keeps hitting the cap, Compare needs the verdict as it was at the poll, or a person changes `search_for` and Compare misreads a kept `passed_over`.

### Compare reads other areas' tables
**Chose:** `compare_list` reads `want`, `part`, `title`, `refusal`, `job`, `job_part` and `step_result` directly. It depends on these engine fields: a job's `state`, `stage`, `choose_at` and `release.name`, and a step's `step = 'rule chain'`, `outcome`, `reason` and `release_name`.
**Over:** a reader exported by the engine or by this crate.
**Because:** it reads each table once for all rows. The one engine reader it calls is `looks_for_better`, for the held-file rule it must not repeat ([compare.md](compare.md)).
**Revisit if:** those fields change shape.

## Older stores

### Removed kinds are rewritten in SQL at open
**Chose:** each open turns a title of the removed kind `daily_show` or `anime` into `show` with the tag `daily` or `anime` as `added` (over `removed` too), and the same kinds in `match_attempt`'s candidates into `show`.
**Over:** an alias on `Kind`; the rule in config.md, [A removed key or a renamed kind is rewritten once, before load](config.md#a-removed-key-or-a-renamed-kind-is-rewritten-once-before-load).
**Because:** `refreshed_shows`, `title_list`'s `kinds`, the gauges and `match_attempt` read `$.kind` in SQL, which an alias never reaches. An alias would also let every input take the old words again. The tag is `added` because no shipped automation gives it from the kind.
**Revisit if:** no kept store can still hold the removed kinds.

### An older store's titles get their one want at open
**Chose:** each open runs `first_start` in the same transaction as the kind rewrite. The removed `follow` key on a title body marks what it has yet to handle; the rules are in `first_start`. It logs `title.requested`, and `fulfill` may log `title.completed` or `title.reopened`, but it publishes nothing: nothing listens yet.
**Over:** a call from the binary after config loads; a marker row saying the pass ran.
**Because:** no rule needs a profile from config, and running at open means nothing can write a title first and drop the key. A title with a profile, no held file and no `follow` gets a canceled want, not a missing one, so nothing is downloaded that nobody asked for again.
**Revisit if:** no kept store can still hold `follow`.

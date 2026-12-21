# Wants

### Titles, Parts, Wants and Warnings have their own crate
**Chose:** `bowerbird-wants` holds their tables, reads, writes and operations, with Tags, the gauges and Retention, whose pruning depends on open Wants. It sits above the store and below library, metadata, import and the engine. The store keeps the connection, the open checks and the event log (#445).
**Over:** keeping them in the store crate; putting them in the engine, which acts on them most.
**Because:** library, metadata, import and the engine all write Wants, so the domain must sit below all of them. In the store it made one crate of the connection and the whole domain. The cost: `want_add` still cannot reach a Metadata source or the engine, so `AskAgainOf`, `MatchAtOf` and `Served` still cross in as functions.
**Revisit if:** one area becomes the only writer of Wants.

### A Part's state is read from expression indexes; joins to files start at the Part
**Chose:** `part_title_state` and `part_state` on `json_extract(body, '$.state')`; `part CROSS JOIN media_file` where a Title's files are looked up.
**Over:** a `state` column, or no index.
**Because:** at 5,000 Titles, 50,000 Parts and 60,000 files (#617) the gauges took 58 ms reading every Part's body, 32 with the indexes. Without `CROSS JOIN` SQLite drove from `media_file_live_media_path` and walked every live file for each Title: a filter by Media path took 72 s, 28 ms with it. [`query_plans.rs`](../../crates/bowerbird/src/query_plans.rs) checks the plans of each page, a scrape and the backlog search on a store of one Title: nothing runs ANALYZE, so SQLite plans from default estimates and an empty store plans as a full one.
**Revisit if:** EXPLAIN QUERY PLAN shows a hot `part` query reading the body.

### The name, year and added sorts use no index
**Chose:** `title_list` sorts by `year` on `json_extract` like the name order, and by `added` on the Title's first media file id, which sorts by creation. Before a Title's row is deleted or given a new id, `keep_first_file` copies its oldest id onto the Title as `first_file_id`, once (#2466).
**Over:** an expression index for the year; an `added_at` in the body; the Title's own id, which dates a wanted Title from its Want, not its first file; an arrival time written with every Title's first file.
**Because:** at 5,000 Titles, 14,000 Parts and 11,000 files (release build, median of 9) a first page takes 16 ms by name, 16 by year and 19 by added; the filter, not the sort, is the cost. A file's id already is its arrival time while its row stays. An upgrade at the old file's path deletes the replaced row, and a file found replaced on disk gets a new id: either put the Title first though nothing new arrived. Kept only then, a Title stored before needs no rewrite. The cost: a Title whose files all went and came back keeps its place by its first file.
**Revisit if:** a first page passes 50 ms.

### The size sort reads a liveness index
**Chose:** `media_file_live_bytes`: live files by Part with resolution, Media path, path and bytes, so a Title's `bytes` (distinct Media path and path, as the gauges count a multi-episode file) and its lowest resolution come from the index alone (#772).
**Over:** reading each file's body.
**Because:** at 5,000 Titles, 50,000 Parts and 61,000 files (release build, median of 9) the first page by size took 70 ms reading bodies, 43 ms with the index; by name, 1080p or better and below 1080p stayed within noise of 20, 30 and 30 ms. The cost: one more index entry per file written.
**Revisit if:** the first page by size passes 50 ms.

### The Complete filter counts in Rust
**Chose:** `complete` binds the Titles `PartCounts::complete` calls short, counted over every Title with a Part not `available` (#2022).
**Over:** the out-day rule written again in SQL.
**Because:** whether a Part is out hangs on its dates, the later episodes of its season and today (`part::is_out`); a second copy in SQL is how the filter and the card came to disagree. The cost: at 5,000 shows of 10 Parts, half with an unheld aired episode (release build, median of 9), `titles` takes 66 to 74 ms with the filter on against 12 off, and `title_list` reads it twice.
**Revisit if:** a first page with `complete` set passes 150 ms.

### Titles by Profile are counted from the body
**Chose:** `want::titles_by_profile` groups `title` on `json_extract(body, '$.profile_id')` with no index.
**Over:** an expression index on the Profile.
**Because:** at 5,000 Titles of 1.7 KB bodies the count takes 7.5 ms, once per `profile_list`; an index would be written on every Title change to save that.
**Revisit if:** `profile_list` is read on a hot path or the count passes 50 ms.

### A served type with computed fields has a Record beside it
**Chose:** `TitleRecord` beside `Title`, `PartRecord` beside `Part`, `WantRecord` beside `Want`, `WarningRecord` beside `Warning`; served types are unchanged.
**Over:** storing the served type.
**Because:** `Title::removed` and its visible `tags` are computed from `removed_at` and each Tag's origin; `Part` must stay `Eq`, and its Download progress holds a float; `Want` embeds its Title and progress; `Warning` its Title, Parts and answers.
**Revisit if:** a served type stops computing anything.

### Removed Kinds are rewritten in SQL at open, read as show in the log
**Chose:** each open turns a Title of the removed Kind `daily_show` or `anime` into `show` with the Tag `daily` or `anime` as `added` (over `removed` too), and the same Kinds in `match_attempt`'s candidates into `show` (#930). The log keeps what it logged: every Event read takes such a Title in `title`, `want.title` or `warning.title` as `show` with the Tag (#931).
**Over:** an alias on `Kind`; rewriting the log; the same rule as config.md's [A removed key or a renamed kind is rewritten once, before load](config.md#a-removed-key-or-a-renamed-kind-is-rewritten-once-before-load).
**Because:** `refreshed_shows`, `title_list`'s `kinds`, the gauges and `match_attempt` read `$.kind` in SQL, which an alias never reaches. An alias on `Kind` would let every input take the old words again. The log is history, so it is read, not rewritten ([store.md](store.md#cancelled-is-rewritten-as-canceled-at-open-the-log-too) says why #1344 differs). `added`, since the Classifier no longer gives the Tag from the Kind and the Kind numbered the show before #927.
**Revisit if:** no kept store or Event log can still hold the removed Kinds.

### An older store's Titles get their one Want at open
**Chose:** each open runs `first_start` in the same transaction as the Kind rewrite, and the removed `follow` key on a Title body marks what it has yet to handle; the rules are the table in #1057 (#1062). It logs `want_added`, and `fulfill` may log `want_fulfilled` or `reopened`, but publishes nothing: nothing listens yet.
**Over:** a call from the binary after Config loads; a marker row saying the pass ran.
**Because:** no rule needs a Profile from Config, and running at open means nothing can write a Title first and drop the key. Only bodies written before `follow` moved onto the Want hold it, so the key is the marker. A Title with a Profile, no held file and no `follow` is canceled, not missing, so nothing is fetched that nobody asked for again.
**Revisit if:** no kept store can still hold `follow`.

### Retention reads other areas' tables
**Chose:** `retention` deletes from `job`, `job_part`, `step_result` and checks `refusal` and `sink_cursor` directly. A Sink cursor's Event cannot go, since only Events before the lowest one do, so no foreign key is needed.
**Over:** each area pruning its own tables.
**Because:** what may go depends on Wants, Warnings, Refusals and Sinks together; one place keeps the rules side by side. Each Part's latest Job stays, since the worker's search schedule reads it. Tests create the other areas' tables from their SQL by path.
**Revisit if:** an area's tables change shape often; then each area exports its own prune, as the engine already does for `release_seen` (feed.rs).

### Compare reads other areas' tables
**Chose:** `compare_list` reads `want`, `part`, `title`, `refusal`, `job`, `job_part` and `step_result` directly. It depends on these engine fields: a Job's `state`, `stage`, `choose_at` and `release.name`, and a step's `step = 'rule chain'`, `outcome`, `reason` and `release_name`.
**Over:** a reader exported by the engine or by this crate.
**Because:** it reads each table once for all rows. The one engine reader it calls is `looks_for_better`, for the held-file rule it must not restate (compare.md).
**Revisit if:** those Job or step fields change shape.

### Retention runs apart from the Engine
**Chose:** `Retention::prune`, run by the `pruning` Schedule ([schedules.md](schedules.md)) in its own task.
**Over:** a step in the Engine's worker.
**Because:** a long prune never holds up Jobs.

What goes, daily unless said; a setting of `0s` keeps for ever:

| What | Goes | Never |
|---|---|---|
| Events | after `pruning.keep_activity` (`365d`) | the newest; one naming an open Want, open Warning or a Refusal's Job; any from the lowest Sink cursor on |
| Finished Jobs, with their Parts and steps | after `pruning.keep_jobs` (`90d`) | running, seeding or seeding out; of a Title with an open Want or Warning; refused; with a placing file; a Part's latest |
| A Part's latest Job's judged-Release steps | after `pruning.keep_jobs` | its search, choose, download client, placer, refuse, guard and needs help steps |
| Seen Release ids | at each Feed poll, after 14 days | |
| Feed rejects | after 14 days; past 200 for a Title, the oldest at once | |
| Schedule runs | at each run of that Schedule, past the newest 10 | |

### A Part's latest Job loses its judged Releases
**Chose:** past `pruning.keep_jobs`, a Job kept as a Part's latest loses its `rule chain` step per Release and Tracker; the other steps stay.
**Over:** keeping them, about 50 MB a year at 5,000 Titles that no age ever pruned; deleting the Job, which the worker's search schedule reads.
**Because:** only the Job story's Seen table and `compare_list` read them once a Job ended. The choose step still names the Release taken and counts those judged; `missed` reads that step, `release_explain` judges the Releases it is given, and `refusal::back_to_work` reads a stopped Job, which stays whole. At 50,000 Jobs of 17 steps and 200,000 Events, the first run took 6.7 s in batches of 500, a day's run after it 150 ms.
**Revisit if:** something needs an old Job's judgments.

### A Feed reject keeps the Release, not its verdict, save Passed over and Not listed
**Chose:** `feed_reject` keeps a Feed Release Decide turned down for a Title with an open Want: its Tracker, name, size, seeders and links, for 14 days, at most 200 per Title (#1297). Kept in Active and in Shadow. It also keeps a Feed Release from a Tracker not used for the Title, flagged `passed_over` (#1526), and one naming an episode the source did not list at the poll, flagged `not_listed` (#1770).
**Over:** keeping nothing, so the comparison (#1241) reads a Release Bowerbird saw as never seen; keeping the Rule's verdict too.
**Because:** the comparison asks why Bowerbird passed on what Sonarr or Radarr took, and only the Release lets `release_explain` answer that again. It judges at read time, so a stored verdict would only go stale. `passed_over` and `not_listed` are the facts stored: `release_explain` cannot see the Tracker, nor what the source listed at the poll, and neither flag is judged again. A row is about 500 bytes with its index. A busy Feed shows about 860 Releases a day (the Tracker Two fixture: 100 in 2.8 hours), so at most about 430 KB a day per Tracker even if all of them were turned down for wanted Titles. The cap holds one Tracker page's 16 Releases of one show from three Trackers four times over.
**Revisit if:** a busy Title keeps hitting the cap, the comparison needs the verdict as it was at the poll, or a person changes `search_for` and Compare misreads a kept `passed_over`.

### Retention logs one Event a day at most
**Chose:** the Schedule runs daily and logs `history_pruned` only when an Event or a Job went, never `schedule_ran`. Trimming alone logs nothing; the run's outcome counts it and names a Sink holding Events past `pruning.keep_activity`.
**Over:** hourly, logging both Events each run that pruned.
**Because:** two Events an hour to say a handful went filled the log they pruned. A Sink that never catches up keeps the whole log, and its outcome is where someone looking at the Schedule sees it.
**Revisit if:** a Sink holding the log needs a Warning.

### Re-scoping reads the library's `media_file`
**Chose:** `want::rescope` queries `media_file` to tell a skipped Part with a file (`available`) from one without.
**Over:** passing the answer in, or a column on `part`.
**Because:** one `EXISTS` beats plumbing; the binary always creates the library area's tables.
**Revisit if:** the wants area must run without the library area.

### No Tracker, Read-only, No place and file quality are served, never logged
**Chose:** every Want read fills the facts the store holds (stuck Downloads, the client Warning); the reads for a page (`want_list`, `want_get`, `want_add`, `title_list`, `title_get`, `title_search`, `title_lookup`, and `warning_list` and `warning_get` for `title_want`) add what `want::Served` brings in from Config, the Probes and the engine's file judging, through `want::with_state` (#1198). Events keep the stored word.
**Over:** filling them in `want::get`, which every Event and the engine also read.
**Because:** the wants crate cannot see Trackers, Media paths, Probes or measured files, and threading them through every Want read would reach the engine and the Event log for words only pages need. None of them changes a Part, so a logged word would go stale when Config or a Probe changes. Judging the files costs the Library page: at 5,000 Titles, 50,000 Parts and 60,000 files (release build, median of 9) a held page of 60 takes 83 ms, 75 ms when the files are not judged, with each Profile compiled once a call (`want::JudgedOf` takes every Title at once).
**Revisit if:** an Event consumer needs the word (a reader of the log saying why nothing happens).

### A running upgrade shows in the word, not in the counts
**Chose:** a held file's running upgrade reaches `WantState::of` as `WantFacts::upgrades`, read from its Job's Stage. Its Part stays counted as held, so `fulfill` and `want_list`'s filter keep the Want done (#1432).
**Over:** counting the Part as downloading in `WantProgress`.
**Because:** the project's ruling on #1057 shows the working word while a done Want's upgrade runs, then Done again. Counting the Part would reopen the Want and log `want_changed` reopened and `want_fulfilled` for every upgrade. `WantProgress` is also stored in Events and served.
**Revisit if:** a page needs the number of files being upgraded.

### `want_list` works out every listed Want's state before paging
**Chose:** read every Want whose name matches, done and canceled ones too, work out each state in Rust, then filter, count, sort and page (#2142).
**Over:** a coarse state rank in SQL with `LIMIT`, as before #1064; reading done Wants only when `states` names Done and counting them from `done_at` (#1825).
**Because:** the state needs facts SQL cannot see (Trackers, Probes, file quality). A fulfilled Want is `off_target` or `available` by its files' sizes, so `done_at` no longer says which, and a count from it would disagree with the rows. The cost: every call judges the files of the whole Library, as the next search's forecast already does.
**Revisit if:** the Wants page gets slow on a large library.

### Best seen is read from the last search, not kept
**Chose:** `best_seen` is the `best` of the `missed` a Want already serves, per season with nothing held, and its Trackers come from that Job's `rule chain` steps (#1825). `last_attempt` reads its word from the newest Job not canceled, or the `match_attempt` row while unmatched. Both read the engine's tables directly, like Compare.
**Over:** a stored best per Part; the Feed rejects, which keep Releases but no verdict.
**Because:** the store keeps every fact already, so nothing new is written and the store stays frozen. The cost: past `pruning.keep_jobs` a Part's latest Job loses its `rule chain` steps, so its Trackers read empty while the rest stays.
**Revisit if:** a missing film's latest Job routinely outlives `pruning.keep_jobs`.

### A last search is dated when the Trackers were asked
**Chose:** a matched Want's `last_attempt.at` is its `searched_at`; only a first search not sent yet reads its Job's `updated_at` (#2224).
**Over:** the newest Job's `updated_at`.
**Because:** `updated_at` moves until the Job ends, so the card read when a search failed and the page when it began. The cost: the time is any Part's newest search, a skipped Part's or a canceled Job's included, while the word is the newest Job not canceled, so the two can come from different Jobs.
**Revisit if:** a card's word does not fit its time.

### The next search is foreseen at each read
**Chose:** `Engine::search_starts` runs the search pacer and the backlog search's queue (`BacklogSearch::starts`) forward from now on each `want_list` and `want_get`, a season of one state as one search (#1825). It reads what the backlog search reads, so it judges the held files of open Wants, and of done ones for a file off target (#2142).
**Over:** the time a Part becomes due, `searched_at` plus the backlog search's rest; storing a schedule.
**Because:** at 4 searches an hour a queue of hundreds drains over days, so a due time alone reads "now" long before the search. A stored time goes stale with every search, setting and Feed gap. The cost: a `missing_search` run not yet started is not foreseen, and the backlog search covers those Parts anyway.
**Revisit if:** the Wants page gets slow, or a Tracker without a Feed is common.

### A merged-in Part takes the Want's Scope, but never back on
**Chose:** a Part a match or Refresh merges in from another Title (#1575) resolves under the Want's Scope as an existing Part, counted `Before`. A held one outside the Scope reads `skipped`, its file kept. A `skipped` one with no live file stays `skipped` when its file is gone or the source does not list it.
**Over:** keeping the moved Part's state; resolving every moved Part, as `apply_scope` does.
**Because:** a kept state left the Want blind to episodes it asked for, and upgraded held ones it did not. A file that is gone had its `file_gone` answered, or the merge would have been refused, so `missing` would undo a person's answer. An unlisted episode is never searched (BEHAVIORS 6.3).
**Revisit if:** a person can skip a single Part by hand; that would need a stored mark, not the file rows.

### A held Part outside the Scope is stored `skipped` and read `available`
**Chose:** the stored state stays the Want's: a held Part outside its Scope is `skipped`. The Library's reads (`title_get`, `title_list`'s counts, the episodes gauge) take a `skipped` Part with a live file as `available` (#2014).
**Over:** storing it `available` and checking the Scope wherever a Want reads its Parts.
**Because:** every Want reader (progress, done, judging, upgrade search, Feeds, stopping) already ignores `skipped` (model.md); a Scope check would have to be remembered in each. The Library reads Part state in three places: `title_get` and `want::part_counts` through `held_state`, and the episodes gauge, which repeats it in SQL. Cancel (`let_go`) stores a held Part `available` (#1930); that split is intended.
**Revisit if:** another Library read of Part state appears.

### A canceled Want keeps the Scope it had on its record
**Chose:** a cancel writes the Scope before it to `WantRecord::canceled_scope`, which `want_get` serves as `ask_again` (#1863).
**Over:** reading the newest `want_added` or `want_rescoped` Event with a Scope.
**Because:** Retention prunes the Event log, so the way back would depend on the Want's age; one optional field read only for canceled Wants costs nothing.
**Revisit if:** a Want needs more of its past Scopes than the last one.

### A Download in error reads Error before Client down
**Chose:** a Part whose Download the client stopped on its own error counts as `error`, and `WantState::of` reads Error before Client down (#1989).
**Over:** Client down first, as for every other running Part.
**Because:** a client coming back leaves that Download in error, so Error is the word that still holds after. Client down reads only a `client_unavailable` not in Client state `error`: that one answers, and every other Want keeps its Download's word (#2047). The cost: while the client is truly down, a Download stored in error keeps reading Error, its last known word.
**Revisit if:** the client coming back clears a Download stored in error.

### A Want records that its Scope came from what its Title held
**Chose:** a `held_scope` flag on the stored Want, set by `ask_held_in` (2.11, Adopted Profile) and first start, and cleared by a Scope set whole (#2184).
**Over:** reading who set the Scope from the Event log.
**Because:** the Event log is pruned. A Want stored before #2184 lacks it and reads as a person's Scope, so 4.4 holds as it was for those Wants.

### A row's Wants better is judged with its page; only the filter judges the library (#2812)
**Chose:** `want::titles` reads each row's `wants_better` from its Want's progress, which `with_state` already judged, and judges only the page's Titles with no Want. Only the `wants_better` filter judges the whole library.
**Over:** one whole-library set carried across the pages of a Library read.
**Because:** it is the smaller change, and nothing outlives a request, so nothing goes stale after a save. A read page by page judges each Title once; timings are on #2818.
**Revisit if:** another page reads the `wants_better` filter page by page.

### A page reads each row's files once; only the first page places the whole library (#2813)
**Chose:** a `title_list` request reads each row's files once (`PageFiles`, two statements a page since #2830), and both judging and `held_rates` use that read. Every Title the filter matches is placed only for the first page's `media_paths` and `all`, or to filter by `media_path_id`. Other pages place only their rows and serve no counts. The Library asks with `counts: false`, since it counts its tabs from the rows (#2842).
**Over:** reads or placements kept across requests; counts on every page.
**Because:** nothing outlives a request, so no write can leave it stale. The Library reads its pages once per load and draws its tabs from the rows. The whole read of 4,960 Titles holding 74,000 files went from 5.4 s to 2.5 s; the timings are on the pull request.
**Revisit if:** a caller needs the counts on a later page.

### A page's total is counted by its own walk of the filter (#2824)
**Chose:** the page statement counts the matching Titles with `count(*) OVER ()`, so `total` comes on every page without a second walk. Only an empty page past the end counts on its own.
**Over:** a total on the first page only, as `media_paths` is.
**Because:** `total` is on every `Page` and ends the read through `next_offset`. Without it the shared shape changes for every caller. The separate count cost 7 to 8 ms a page at 4,960 Titles. The page statement's own sort, 40 to 55 ms on every page, is now the cost.
**Revisit if:** the page statement's sort is made cheap and the count shows again.

### A page works out its rows' states and counts in reads of the whole page (#2830)
**Chose:** a `title_list` page decodes its rows' Parts once (`PageParts`) for both its Wants' states and its counts. Their files, Lookings, `file_gone` Warnings, running upgrades and the Media paths of the rows (for `UnplaceableOf` and the rows both, #2836, #2842) are each one statement for the page. Judging takes each Part's state, running time and kept file from `PageParts` (#2842). A held file's name is parsed only when its audio tracks do not state its languages.
**Over:** reads per Title, and each Part decoded three times.
**Because:** a page runs as many statements for many rows as for 2. On a store of many Titles (many shows of many to many episodes, many files), release build, the whole Library read went from 0.99 to 1.02 s to 0.54 to 0.56 s, and a 500-row page from 0.74 to 0.75 s to 0.38 to 0.39 s. What is left is mostly judging: every held file is decoded and judged by its Profile in code (about 130 ms of a 500-row page of shows), which no statement can do. Nothing outlives a request. A page's cost follows its Parts and files, not its rows: a page of long shows costs far more than one of films., the last many rows 287 of each.
**Revisit if:** judging passes half of a page's time.

### Matched is read, not stored: a Title with no id is never matched (#2870)
**Chose:** every read of a match (`Want::matched`, `matched_want!`, `matched_title!`) also asks for an id. A stored `matched_at` or `metadata_at` on a Title with none is left as written and not trusted.
**Over:** a sweep at start that clears `matched_at` on those Wants.
**Because:** stored records are never rewritten at start. Older builds, and a match whose ids stay with a Title it is kept apart from, leave that shape. Such a Want may keep Parts from that match: the search reads (`missing`, `available`, `available_done`) ask for the match themselves.
**Revisit if:** a new read of `matched_at` skips the macros, or a fourth id source arrives: `has_id!` and `ExternalIds::is_empty` list the sources apart and must change together.

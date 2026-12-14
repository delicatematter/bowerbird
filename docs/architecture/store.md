# Store

### No migrations: an entity is a document
**Chose:** each area's `tables.sql` holds only `CREATE ... IF NOT EXISTS`, run at every open, so a new table or index just appears. An entity is a row of id, the few columns that never change (a parent id, a UNIQUE key) and `body`: its record struct through `record::encode` and `record::decode`. Each kind has its own read and write functions; the write copies the columns from the struct, parent ids included. Every table is a document kind or a kept table. Documents: `schedule`, `schedule_run`, `user`, `sink_cursor`, `indexer_rate_limit`, `indexer_sign_in_hold`, `media_file`, `library_unmatched`, `library_last_scan`, `library_scan_refusal`, `media_path_storage`, `job`, `step_result`, `match_attempt`, `refusal`, `feed`, `collected_release`, `title`, `part`, `want`, `warning`, `compare_record`. Kept as tables, a log, set or index whose columns are all it will hold: `event`, `release_seen`, `credential`, `placing`, `job_part`, `library_ignored`, `onboarding_skipped`, `compare_read`.
**Over:** numbered migrations, or a column per field.
**Because:** a product decision. A body cannot disagree with its columns, and a field change costs no SQL. The cost: SQL on a field is `json_extract`, a CHECK is not compared, and no database constraint covers a field inside a body.
**Revisit if:** a needed change is one no reader rule reads.

### A media file's liveness is read from expression indexes
**Chose:** expression indexes on liveness ([tables.sql](../../crates/bowerbird-library/tables.sql)).
**Over:** `replaced_by` and `gone_at` as columns (#569's objection), or no index.
**Because:** at 5,000 Titles, 50,000 Parts and 60,000 files (#615), reading the body made the Library page 36 ms (20 with columns), its resolution filter 120 ms, the gauges 95 ms and a scan's paths 48 ms; with the indexes, which cover those queries, 13, 38, 28 and 14 ms. The cost: a query uses an index only when it spells the expression exactly as the index does.
**Revisit if:** EXPLAIN QUERY PLAN shows a hot `media_file` query reading the body.

### A Part's state is read from expression indexes; joins to files start at the Part
**Chose:** `part_title_state` and `part_state` on `json_extract(body, '$.state')`; `part CROSS JOIN media_file` where a Title's files are looked up.
**Over:** a `state` column, or no index.
**Because:** at the same size (#617) the gauges took 58 ms reading every Part's body, 32 with the indexes. Without `CROSS JOIN` SQLite drove from `media_file_live_media_path` and walked every live file for each Title: a filter by Media path took 72 s, 28 ms with it. [`query_plans.rs`](../../crates/bowerbird/src/query_plans.rs) checks the plans of each page, a scrape and the comb on a store of one Title: nothing runs ANALYZE, so SQLite plans from default estimates and an empty store plans as a full one.
**Revisit if:** EXPLAIN QUERY PLAN shows a hot `part` query reading the body.

### A Media path's Titles are counted from a third liveness index
**Chose:** `media_file_live_media_path_part`, live files by Media path with their Part, for `media_path_list`'s `held` (#516).
**Over:** the two liveness indexes alone.
**Because:** at 5,000 Titles, 50,000 Parts and 60,000 files (release build, median of 9) `held` took 64 ms: neither index has both `media_path_id` and `part_id`, so every live file's row was read. With the index it takes 36 ms, the Part join and the distinct pairs being the rest. Summing bytes and counting the Library's distinct Titles too (#781) took it from 19 to 26 ms on a later machine; the Titles' pairs are materialized once for both. The cost: one more index entry per file written.
**Revisit if:** `held` passes 50 ms.

### An Event's Title is read from an expression index
**Chose:** `event_title`, on the Title id wherever an Event keeps it (`title`, `want.title` or `warning.title`) and `seq`, for `event_list`'s `title_id` (#778).
**Over:** a `title_id` column on `event`, or no index.
**Because:** a column changes a kept table and would be null on every older row; the expression covers them from the first open. At 200,000 Events of 0.7 KB (5,000 Titles) one Title's page took 340 ms walking the log, 0.1 ms with the index; building it on that store took 0.2 s and 4.6 MB. The cost: the three paths are spelled out in `event_log::TITLE_ID`, in tables.sql and in Activity.tsx's `titleIdOf`, and an Event kind keeping its Title elsewhere is not found by it.
**Revisit if:** an Event names a Title under another key.

### The name, year and added sorts use no index
**Chose:** `title_list` sorts by `year` on `json_extract` like the name order, and by `added` on the Title's first media file id, which sorts by creation.
**Over:** an expression index for the year; an `added_at` in the body; the Title's own id, which dates a wanted Title from its Want, not its first file.
**Because:** at 5,000 Titles, 14,000 Parts and 11,000 files (release build, median of 9) a first page takes 16 ms by name, 16 by year and 19 by added; the filter, not the sort, is the cost. A file's id already is its arrival time, so a stored time would be a second copy. The cost: a Title whose files all went and came back keeps its place by its first file.
**Revisit if:** a first page passes 50 ms.

### The size sort reads a liveness index
**Chose:** `media_file_live_bytes`: live files by Part with resolution, Media path, path and bytes, so a Title's `bytes` (distinct Media path and path, as the gauges count a multi-episode file) and its lowest resolution come from the index alone (#772).
**Over:** reading each file's body.
**Because:** at 5,000 Titles, 50,000 Parts and 61,000 files (release build, median of 9) the first page by size took 70 ms reading bodies, 43 ms with the index; by name, 1080p or better and below 1080p stayed within noise of 20, 30 and 30 ms. The cost: one more index entry per file written.
**Revisit if:** the first page by size passes 50 ms.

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

### A newer build keeps the stored state
**Chose:** a stored-shape change follows the reader rules in [rust.md](../conventions/rust.md#stored-records); a `tables.sql` changes only by adding a table, which must read sensibly empty on an older store, or an index. A change to an existing table's columns or keys, or one Rust cannot read, is agreed first. One guard: `crates/bowerbird/tests/kept_state.rs` starts the current binary on captured folders and a `sqlite3 .dump` of their store ([fixture](../../crates/bowerbird/tests/fixtures/kept_state/README.md)) and checks it through REST. When it fails, the reader is wrong, not the fixture; it is re-captured only at a planned reset the director announces on #2. A removed or renamed key in a stored Config item or `settings.yaml` must not stop a start (#568).
**Over:** numbered migrations, a wipe on each shape change, or no upgrade test.
**Because:** a product decision. The fixture stands in for people's stores: re-capturing it hides the change that would refuse theirs.

### Removed Kinds are rewritten in SQL at open, read as show in the log
**Chose:** each open turns a Title of the removed Kind `daily_show` or `anime` into `show` with the Tag `daily` or `anime` as `added` (over `removed` too), and the same Kinds in `match_attempt`'s candidates into `show` (#930). The log keeps what it logged: every Event read takes such a Title in `title`, `want.title` or `warning.title` as `show` with the Tag (#931).
**Over:** an alias on `Kind`; rewriting the log; the same rule as config.md's [A removed key or a renamed kind is rewritten once, before load](config.md#a-removed-key-or-a-renamed-kind-is-rewritten-once-before-load).
**Because:** `refreshed_shows`, `title_list`'s `kinds`, the gauges and `match_attempt` read `$.kind` in SQL, which an alias never reaches. An alias on `Kind` would let every input take the old words again. The log is history, so it is read, not rewritten. `added`, since the Classifier no longer gives the Tag from the Kind and the Kind numbered the show before #927.
**Revisit if:** no kept store or Event log can still hold the removed Kinds.

### An older store's Titles get their one Want at open
**Chose:** each open runs `first_start` in the same transaction as the Kind rewrite, and the removed `follow` key on a Title body marks what it has yet to handle; the rules are the table in #1057 (#1062). It logs `want_added`, and `fulfil` may log `want_fulfilled` or `reopened`, but publishes nothing: nothing listens yet.
**Over:** a call from the binary after Config loads; a marker row saying the pass ran.
**Because:** no rule needs a Profile from Config, and running at open means nothing can write a Title first and drop the key. Only bodies written before `follow` moved onto the Want hold it, so the key is the marker. A Title with a Profile, no held file and no `follow` is cancelled, not missing, so nothing is fetched that nobody asked for again.
**Revisit if:** no kept store can still hold `follow`.

### Open refuses a store whose tables differ
**Chose:** at open, the files run in a fresh in-memory database and every table there is compared with the store's by what SQLite's pragmas report: columns (name, type, NOT NULL, default, primary key), UNIQUE constraints, foreign keys, STRICT. The first difference of each table, and each table no file defines, go in an error that says to wipe. Indexes, triggers and CHECKs are left out; changing an index or a trigger means a new name. The check runs before the files, so an index on a column an older table lacks fails with ours, not SQLite's.
**Over:** comparing `sqlite_schema.sql` text, or no check.
**Because:** a comment or whitespace edit in a file must never ask for a wipe, and a changed table must never be used silently.
**Revisit if:** a CHECK or trigger change needs catching; the pragmas cannot see either.

### One connection behind a mutex, on the blocking pool
**Chose:** one `rusqlite::Connection` behind a `std::sync::Mutex`, every call through `spawn_blocking`.
**Over:** a connection pool (`r2d2`), or `tokio-rusqlite`.
**Because:** SQLite allows one writer anyway, and our reads are small. Twenty lines of our own beat a dependency.
**Revisit if:** a long read (a UI listing, an export) visibly stalls writes; then add read-only connections. At full size the longest hold is a scan's commit, about 210 ms (measured at 565 Titles); `bowerbird_store::sql=debug` logs such waits with their caller.

### One process opens the store
**Chose:** `serve` opens the file and runs every `tables.sql` as it starts, so a bad path or an outdated store fails the start. No busy timeout, no `IMMEDIATE` open, no lock across processes.
**Over:** opening on first use, and guards for a second process.
**Because:** only `serve` is left (#520), and its one connection is the only writer.
**Revisit if:** a second process opens the store.

### SQLite's temporary storage is in memory
**Chose:** `PRAGMA temp_store = MEMORY` at open, so sorts, temporary tables and statement journals never touch a file.
**Over:** a temporary folder inside the state folder, cleaned at start and named through `SQLITE_TMPDIR`.
**Because:** the scratch image has no `/var/tmp`, `/usr/tmp` or `/tmp`, and `/` is not writable, so a spill to a file fails the statement. The largest spill is an index build at open, tens of MB; nothing runs VACUUM.
**Revisit if:** a statement sorts or rewrites a whole large table each run (an export, a VACUUM); then point `SQLITE_TMPDIR` at a folder inside the state folder.

### Append-only enforced by triggers
**Chose:** `BEFORE UPDATE` and `BEFORE DELETE` triggers on `event` that abort; the delete one only for Events less than a day old.
**Over:** a convention, or dropping the delete trigger for Retention.
**Because:** costs nothing and catches the mistake in the crate that makes it, while Retention (at least a day, `retention.events`) can still delete.

### Retention reads other areas' tables
**Chose:** `retention` deletes from `job`, `job_part`, `step_result` and checks `refusal` and `sink_cursor` directly. A Sink cursor's Event cannot go, since only Events before the lowest one do, so no foreign key is needed.
**Over:** each area pruning its own tables.
**Because:** what may go depends on Wants, Warnings, Refusals and Sinks together; one place keeps the rules side by side. Each Part's latest Job stays, since the worker's search schedule reads it. Tests create the other areas' tables from their SQL by path.
**Revisit if:** an area's tables change shape often; then each area exports its own prune, as the engine already does for `release_seen` (feed.rs).

### Retention runs apart from the Engine
**Chose:** `Retention::prune`, run by the `retention` Schedule ([schedules.md](schedules.md)) in its own task.
**Over:** a step in the Engine's worker.
**Because:** a long prune never holds up Jobs.

What goes, daily unless said; a setting of `0s` keeps for ever:

| What | Goes | Never |
|---|---|---|
| Events | after `retention.events` (`365d`) | the newest; one naming an open Want, open Warning or a Refusal's Job; any from the lowest Sink cursor on |
| Finished Jobs, with their Parts and steps | after `retention.jobs` (`90d`) | running, seeding or seeding out; of a Title with an open Want or Warning; refused; with a placing file; a Part's latest |
| A Part's latest Job's judged-Release steps | after `retention.jobs` | its search, choose, download client, placer, refuse, guard and needs help steps |
| Seen Release ids | at each Feed poll, after 14 days | |
| Schedule runs | at each run of that Schedule, past the newest 10 | |

### A Part's latest Job loses its judged Releases
**Chose:** past `retention.jobs`, a Job kept as a Part's latest loses its `rule chain` step per Release and Indexer; the other steps stay.
**Over:** keeping them, about 50 MB a year at 5,000 Titles that no age ever pruned; deleting the Job, which the worker's search schedule reads.
**Because:** only the Job story's Seen and Ruled out tables read them once a Job ended. The choose step still names the Release taken and counts those judged; `missed` reads that step, `release_explain` judges the Releases it is given, and `refusal::back_to_work` reads a stopped Job, which stays whole. At 50,000 Jobs of 17 steps and 200,000 Events, the first run took 6.7 s in batches of 500, a day's run after it 150 ms.
**Revisit if:** something needs an old Job's judgments.

### Retention logs one Event a day at most
**Chose:** the Schedule runs daily and logs `history_pruned` only when an Event or a Job went, never `schedule_ran`. Trimming alone logs nothing; the run's outcome counts it and names a Sink holding Events past `retention.events`.
**Over:** hourly, logging both Events each run that pruned.
**Because:** two Events an hour to say a handful went filled the log they pruned. A Sink that never catches up keeps the whole log, and its outcome is where someone looking at the Schedule sees it.
**Revisit if:** a Sink holding the log needs a Warning.

### No Backups of its own
**Chose:** Bowerbird makes no backups; whatever backs up the machine backs up the state and secrets folders, and the key apart from them. The state is `bowerbird.db` with its `bowerbird.db-wal` and `bowerbird.db-shm`, `config/` and the settings files; the cache folder can be lost. Copy them with Bowerbird stopped, or from a filesystem snapshot (ZFS, btrfs, LVM) that takes all three database files at one instant.
**Over:** a `backup` Schedule and operations (#390 removed them).
**Because:** not core, and the machine's own backup covers it. A copy of the live database, or of its three files at different moments, can be torn.
**Revisit if:** an operator runs Bowerbird where nothing backs up the disk.

### Want operations live in the store crate
**Chose:** `want_add`, `want_list` and `want_get` sit in `bowerbird-store` next to the Want tables.
**Over:** a `bowerbird-want` crate from the start.
**Because:** they read and write the store's own tables, and a crate for them alone would be glue.
**Revisit if:** #445 moves Wants out.

### Re-scoping reads the library's `media_file`
**Chose:** `want::rescope` queries `media_file` to tell a skipped Part with a file (`available`) from one without.
**Over:** passing the answer in, or a column on `part`.
**Because:** one `EXISTS` beats plumbing; the binary always creates the library area's tables.
**Revisit if:** the store must run without the library area.

### The New Want Profile goes through auth's user record
**Chose:** `want_add` and `profile_list` read and set it through `want::NewWantProfiles`, two functions the binary passes in from `bowerbird_auth::NEW_WANT_PROFILES`, which read and write the whole `UserRecord`.
**Over:** SQL on `user` from the store crate, or moving `UserRecord` into it.
**Because:** a Document has one write function, and the store crate cannot name the auth crate, which depends on it. `UnplaceableOf` and `IndexerPrioritiesOf` cross the same way.
**Revisit if:** Wants move out of the store crate (#445) into one that can depend on auth.

### No Tracker, Read-only, No place and file quality are served, never logged
**Chose:** every Want read fills the facts the store holds (stuck Downloads, the client Warning); the reads for a page (`want_list`, `want_get`, `want_add`, `title_list`, `title_get`, `title_search`, `title_lookup`, and `warning_list` and `warning_get` for `title_want`) add what `want::Served` brings in from Config, the Probes and the engine's file judging, through `want::with_state` (#1198). Events keep the stored word.
**Over:** filling them in `want::get`, which every Event and the engine also read.
**Because:** the store cannot see Indexers, Media paths, Probes or measured files, and threading them through every Want read would reach the engine and the Event log for words only pages need. None of them changes a Part, so a logged word would go stale when Config or a Probe changes. Judging the files costs the Library page: at 5,000 Titles, 50,000 Parts and 60,000 files (release build, median of 9) a held page of 60 takes 83 ms, 75 ms when the files are not judged, with each Profile compiled once a call (`want::JudgedOf` takes every Title at once).
**Revisit if:** an Event consumer needs the word (a reader of the log saying why nothing happens).

### `want_list` works out every listed Want's state before paging
**Chose:** read every Want the filter can match, work out each state in Rust, then filter, sort and page. Done and Cancelled ones are read only when `states` names them (`done_at` and the Scope say so in SQL).
**Over:** a coarse state rank in SQL with `LIMIT`, as before #1064.
**Because:** the state needs facts SQL cannot see (Indexers, Probes, file quality), and a page sorted or filtered on a guess shows the wrong Wants. Done Wants, most of a library, are skipped by default.
**Revisit if:** a library with thousands of open Wants makes the Wants page slow.

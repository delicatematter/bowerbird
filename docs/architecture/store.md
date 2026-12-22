# Store

### No migrations: an entity is a document
**Chose:** each area's `tables.sql` holds only `CREATE ... IF NOT EXISTS`, run at every open, so a new table or index just appears. An entity is a row of id, the few columns that never change (a parent id, a UNIQUE key) and `body`: its record struct through `record::encode` and `record::decode`. Each kind has its own read and write functions; the write copies the columns from the struct, parent ids included. Every table is a document kind or a kept table. Documents: `schedule`, `schedule_run`, `user`, `sink_cursor`, `indexer_rate_limit`, `indexer_sign_in_hold`, `media_file`, `library_unmatched`, `library_last_scan`, `library_scan_refusal`, `media_path_storage`, `job`, `step_result`, `match_attempt`, `refusal`, `feed`, `collected_release`, `title`, `part`, `want`, `warning`, `compare_record`, `feed_reject`, `comb`, `lets_encrypt_failure`. Kept as tables, a log, set or index whose columns are all it will hold: `event`, `removed_user`, `release_seen`, `credential`, `placing`, `in_flight`, `job_part`, `library_ignored`, `onboarding_skipped`, `compare_read`, `finding_ignored`, `replace_asked`.
**Over:** numbered migrations, or a column per field.
**Because:** a product decision. A body cannot disagree with its columns, and a field change costs no SQL. The cost: SQL on a field is `json_extract`, a CHECK is not compared, and no database constraint covers a field inside a body.
**Revisit if:** a needed change is one no reader rule reads.

### A media file's liveness is read from expression indexes
**Chose:** expression indexes on liveness ([tables.sql](../../crates/bowerbird-library/tables.sql)).
**Over:** `replaced_by` and `gone_at` as columns (#569's objection), or no index.
**Because:** at 5,000 Titles, 50,000 Parts and 60,000 files (#615), reading the body made the Library page 36 ms (20 with columns), its resolution filter 120 ms, the gauges 95 ms and a scan's paths 48 ms; with the indexes, which cover those queries, 13, 38, 28 and 14 ms. The cost: a query uses an index only when it spells the expression exactly as the index does.
**Revisit if:** EXPLAIN QUERY PLAN shows a hot `media_file` query reading the body.

### The Library's rare marks are read from partial indexes
**Chose:** `media_file_live_not_found`, `media_file_live_unchecked` and `part_download`, partial indexes holding only the live files marked not found or unfinished and the Parts in a Download.
**Over:** reading every file's and Part's body for a mark few carry.
**Because:** a `title_list` page of 500 shows read 35,000 bodies for them: 32, about 15 and 20 ms on the build machine, under 5 ms each with the indexes (#2830). The unfinished one keeps `media_file_live_bytes`' order, so a Title with several unfinished files shows the same reason as before. The cost: a write that sets or clears a mark updates its index.
**Revisit if:** most files carry a mark.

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

### A newer build keeps the stored state
**Chose:** a stored-shape change follows the reader rules in [rust.md](../conventions/rust.md#stored-records); a `tables.sql` changes only by adding a table, which must read sensibly empty on an older store, or an index. A change to an existing table's columns or keys, or one Rust cannot read, is agreed with the maintainers first. One guard: `crates/bowerbird/tests/kept_state.rs` starts the current binary on captured folders and a `sqlite3 .dump` of their store ([fixture](../../crates/bowerbird/tests/fixtures/kept_state/README.md)) and checks it through REST. When it fails, the reader is wrong, not the fixture; it is re-captured only at a planned reset. A removed or renamed key in a Config item or `settings.yaml` is not a stored record: it refuses the start by name ([settings.md](settings.md#a-key-no-field-names-refuses-the-start)).
**Over:** numbered migrations, a wipe on each shape change, or no upgrade test.
**Because:** a product decision. The fixture stands in for people's stores: re-capturing it hides the change that would refuse theirs.

### Open refuses a store whose tables differ
**Chose:** at open, the files run in a fresh in-memory database and every table there is compared with the store's by what SQLite's pragmas report: columns (name, type, NOT NULL, default, primary key), UNIQUE constraints, foreign keys, STRICT. The first difference of each table, and each table no file defines, go in an error that says to wipe. Indexes, triggers and CHECKs are left out; changing an index or a trigger means a new name. The check runs before the files, so an index on a column an older table lacks fails with ours, not SQLite's.
**Over:** comparing `sqlite_schema.sql` text, or no check.
**Because:** a comment or whitespace edit in a file must never ask for a wipe, and a changed table must never be used silently.
**Revisit if:** a CHECK or trigger change needs catching; the pragmas cannot see either.

### One writer connection, and two readers for long reads
**Chose:** one `rusqlite::Connection` behind a `std::sync::Mutex` for writes and short reads (`Store::call`), and two `query_only` connections for long reads (`Store::read`), each call one snapshot on the first one free. All run on the blocking pool. `title_list` and `media_path_list` read through `read`.
**Over:** one connection for everything; one reader; a pool (`r2d2`), or `tokio-rusqlite`.
**Because:** `media_path_list` answered in 1.66 s when sent with the Library's first page and in 0.12 s alone: it waited for `title_list` on the one connection. WAL lets readers run beside the writer and each other. With one reader (#2830), `media_path_list`'s read of every live file still held the writer, and every request sent with it waited there to be signed in: 0.04 s in-process, 0.11 to 0.19 s on the server. On its own reader nothing waits for it, and the Library asks the rest of its list in two pages read side by side (#2836): the whole list went from 0.49 to 0.33 s on a 650-Title store. The cost: a third long read waits, and a test that traces statements traces the writer and the first reader, which reads one after another always take.
**Revisit if:** three long reads often run at once.

### No UNIQUE index on a Title's external ids
**Chose:** `find_title` and the insert run in one call, so creating a Title never duplicates an external id. A match or refresh that learns an id another Title holds takes that Title in or leaves the id off ([metadata.md](metadata.md)).
**Over:** a UNIQUE index per id source on `title`.
**Because:** each caller finds and inserts in one call on the one connection, so nothing runs between them. [`one_title.rs`](../../crates/bowerbird-engine/tests/one_title.rs) races `want_add` against itself, a scan and an import.
**Revisit if:** the store gains a second connection that writes.

### One process opens the store
**Chose:** `serve` takes an exclusive system lock on `bowerbird.lock` in the state folder before it touches anything there; a second `serve` on the folder exits at once. Then it opens the file and runs every `tables.sql`, so a bad path or an outdated store fails the start. No busy timeout, no `IMMEDIATE` open.
**Over:** a pid file (stale after a crash), waiting for the lock, and a lock inside SQLite.
**Because:** two Bowerbirds on one folder would both take Tasks, run schedules and write the database ([#2696](https://github.com/delicatematter/bowerbird/issues/2696)). The system drops the lock when the process dies.
**Revisit if:** the state folder sits on a network file system whose locks do not hold across machines.

### SQLite's temporary storage is in memory
**Chose:** `PRAGMA temp_store = MEMORY` at open, so sorts, temporary tables and statement journals never touch a file.
**Over:** a temporary folder inside the state folder, cleaned at start and named through `SQLITE_TMPDIR`.
**Because:** the scratch image has no `/var/tmp`, `/usr/tmp` or `/tmp`, and `/` is not writable, so a spill to a file fails the statement. The largest spill is an index build at open, tens of MB; nothing runs VACUUM.
**Revisit if:** a statement sorts or rewrites a whole large table each run (an export, a VACUUM); then point `SQLITE_TMPDIR` at a folder inside the state folder.

### Append-only enforced by triggers
**Chose:** `BEFORE UPDATE` and `BEFORE DELETE` triggers on `event` that abort; the delete one only for Events less than a day old.
**Over:** a convention, or dropping the delete trigger for Retention.
**Because:** costs nothing and catches the mistake in the crate that makes it, while Retention (at least a day, `pruning.keep_activity`) can still delete.

### `cancelled` is rewritten as `canceled` at open, the log too
**Chose:** each open rewrites an older build's Event kind `want_cancelled`, Want state `cancelled` in an Event and Job state `cancelled` (#1344). The log's rewrite drops `event_no_update` and puts it back in the open's transaction.
**Over:** reading the log as written, as removed Kinds are ([wants.md](wants.md#removed-kinds-are-rewritten-in-sql-at-open-read-as-show-in-the-log)); an alias that takes both spellings.
**Because:** the words were renamed with no alias. `event_list`'s `names` filter and the first start's last Want read `name` in SQL, which a read-time rewrite never reaches.

### No Backups of its own
**Chose:** Bowerbird makes no backups; whatever backs up the machine backs up the state and secrets folders, and the key apart from them. The state is `bowerbird.db` with its `bowerbird.db-wal` and `bowerbird.db-shm`, `config/` and the settings files; the cache folder can be lost. Copy them with Bowerbird stopped, or from a filesystem snapshot (ZFS, btrfs, LVM) that takes all three database files at one instant.
**Over:** a `backup` Schedule and operations (#390 removed them).
**Because:** not core, and the machine's own backup covers it. A copy of the live database, or of its three files at different moments, can be torn.
**Revisit if:** an operator runs Bowerbird where nothing backs up the disk.

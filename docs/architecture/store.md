# Store

Everything Bowerbird must remember is in one SQLite file, and every later build must be able to read it. Read this before you change a `tables.sql`, a stored struct, an index, or anything that opens the database or keeps a cache. Without it, a small change to a table makes the next start refuse the store and ask for a wipe.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/store-dark.svg">
  <img src="../diagrams/store-light.svg" alt="How a start opens the store. It takes the lock on the state folder, or exits when another Bowerbird holds it. It compares every table with the ones this build defines, and refuses the start when one differs. Then it adds missing tables and indexes and rewrites a few old words. After that one connection does writes and short reads, and four read-only connections do long reads.">
</picture>

The start takes a lock, checks the tables, adds what is missing, and rewrites a few old words. Only then does it serve. From there on, one connection writes and four read. A row is mostly a JSON `body`, so most changes to stored data are changes to a Rust struct and touch no SQL.

## What is stored where

### SQLite holds state, never cache
**Chose:** one SQLite file for state, memory for short-lived caches, and files that expire for anything fetched from outside.
**Over:** caching in the database.
**Because:** the database stays small and easy to back up, and a cache can be deleted without a thought.

### File cache expiry by modification time
**Chose:** each File cache has one time to live, checked against each file's modification time. A sweep every 10 minutes enforces the size cap and deletes the oldest files first.
**Over:** an expiry header in each file; an index; eviction on every write.
**Because:** a read needs only `stat`, the sweep never opens a file, and a crash leaves nothing to repair. The cost: a cache can go over its cap until the next sweep.
**Revisit if:** a source needs its own lifetime per response (`Cache-Control`), or a cache grows so fast between sweeps that it matters.

### No Backups of its own
**Chose:** whatever backs up the machine backs up Bowerbird.

- Back up the state folder and the secrets folder. Back up the key folder apart from them.
- The state is `bowerbird.db` with its `bowerbird.db-wal` and `bowerbird.db-shm`, `config/` and the settings files. The cache folder can be lost.
- Copy them with Bowerbird stopped, or from a filesystem snapshot (ZFS, btrfs, LVM) that takes all three database files at one instant.

**Over:** a `backup` Schedule and its operations (removed in #390).
**Because:** it is not a core job. A copy of a live database, or of its three files at different moments, can be broken.
**Revisit if:** people run Bowerbird where nothing backs up the disk.

## The shape of the tables

### No migrations: an entity is a document
**Chose:** each area's `tables.sql` holds only `CREATE ... IF NOT EXISTS` and runs at every open, so a new table or index just appears. A table is one of two kinds:

| Kind | Columns | Examples |
|---|---|---|
| Document | an id, the few columns that never change (a parent's id, a UNIQUE key), and `body`: the record struct through `record::encode` and `record::decode` | `title`, `part`, `want`, `job`, `media_file` |
| Kept table: a log, a set or an index | all it will ever hold | `event`, `credential`, `release_seen`, `job_part` |

Each document kind has its own read and write functions. The write copies the columns from the struct, parent ids included.
**Over:** numbered migrations; a column per field.
**Because:** nobody should ever have to run or repair a schema migration. A field change costs no SQL, and a body cannot disagree with its columns. The cost: SQL reads a field with `json_extract`, and no database constraint covers a field inside a body.
**Revisit if:** a needed change is one no reader rule can read.

### A newer build keeps the stored state
**Chose:** what may change, and how:

- A stored struct changes by the reader rules in [rust.md](../conventions/rust.md#stored-records).
- A `tables.sql` only adds: an index, or a table that reads sensibly while empty on an older store.
- A change to an existing table's columns or keys, or one Rust cannot read, is agreed with the maintainers before it is written.

`crates/bowerbird/tests/kept_state.rs` guards this. It starts the current binary on the [fixture](../../crates/bowerbird/tests/fixtures/kept_state/README.md), a store an older build wrote, and reads it through REST. When it fails, the reader is wrong, not the fixture. The fixture is captured again only at a planned, announced reset.
**Over:** numbered migrations; a wipe at each shape change; no upgrade test.
**Because:** an upgrade must never cost people their state. The fixture stands in for their stores: capturing it again hides the very change that would refuse them.

A key in a Config item or in `settings.yaml` is not a stored record: a removed or renamed one refuses the start unless the start rewrites it ([settings.md](settings.md#a-key-no-field-names-refuses-the-start)).

### Open refuses a store whose tables differ
**Chose:** at open, the files run in a fresh in-memory database, and each table there is compared with the store's by what SQLite's pragmas report.

- Compared: each column's name, type, NOT NULL, default and primary key; UNIQUE constraints; foreign keys; STRICT.
- Not compared: indexes, triggers and CHECKs. So a changed index or trigger needs a new name, or an old store keeps the old one.
- The error names the first difference of each table, and each table no file defines, and says to wipe.
- The check runs before the files do. Otherwise an index on a column an older table lacks would fail first, with SQLite's message in place of ours.

**Over:** comparing the text in `sqlite_schema.sql`; no check.
**Because:** a comment or whitespace edit must never ask for a wipe, and a changed table must never be used silently.
**Revisit if:** a CHECK or trigger change needs catching: the pragmas show neither.

### Append-only enforced by triggers
**Chose:** triggers on `event` abort every update, and every delete of an Event less than a day old.
**Over:** a convention; no delete trigger, for Retention's sake.
**Because:** it costs nothing and catches the mistake where it is made. Retention keeps at least a day (`pruning.keep_activity`), so it can still delete.

### `cancelled` is rewritten as `canceled` at open, the log too
**Chose:** each open rewrites three things an older build wrote (#1344): the Event kind `want_cancelled`, the Want state `cancelled` inside an Event, and the Job state `cancelled`. For the log it drops the trigger `event_no_update` and puts it back in the same transaction.
**Over:** reading the log as written, as removed Kinds are ([wants.md](wants.md#removed-kinds-are-rewritten-in-sql-at-open-read-as-show-in-the-log)); an alias that takes both spellings.
**Because:** `event_list`'s `names` filter reads `name` in SQL, which a rewrite at read time never reaches. An alias would keep two spellings of one word forever.

### No UNIQUE index on a Title's external ids
**Chose:** `find_title` and the insert run in one store call, so creating a Title never doubles an external id. When a match or refresh learns an id another Title holds, it takes that Title in or leaves the id off ([matching.md](matching.md)).
**Over:** a UNIQUE index per id source on `title`.
**Because:** there is one writing connection, so nothing runs between the find and the insert. [`one_title.rs`](../../crates/bowerbird-engine/tests/one_title.rs) races `want_add` against itself, a scan and an import.
**Revisit if:** the store gains a second connection that writes.

## Opening and connections

### One process opens the store
**Chose:** `serve` takes an exclusive system lock on `bowerbird.lock` in the state folder before it touches anything there. A second `serve` on the folder exits at once. The database is opened and checked at start, so a bad path or an outdated store fails the start. There is no busy timeout and no `IMMEDIATE` open.
**Over:** a pid file, which is stale after a crash; waiting for the lock; a lock inside SQLite.
**Because:** two Bowerbirds on one folder would both take Tasks, run Schedules and write the database ([#2696](https://github.com/delicatematter/bowerbird/issues/2696)). The system drops the lock when the process dies.
**Revisit if:** the state folder sits on a network file system whose locks do not hold across machines.

### One writer connection, and four readers for long reads
**Chose:** all calls run on the blocking pool, on one of three paths:

| Path | Connection | For |
|---|---|---|
| `Store::call` | the one that writes, behind a `std::sync::Mutex` | writes and short reads |
| `Store::look_up` | one `query_only` one of its own | who a request signs in as |
| `Store::read` | the first free of four `query_only` ones; each call sees one snapshot | what a page reads, like `title_list`, `title_get`, `want_get` and `release_rank` |

**Over:** one connection for everything; one reader; a pool (`r2d2`); `tokio-rusqlite`.
**Because:** with one connection, every request waited for the Library's list, even the check that signs a request in. The sign-in check has its own, or every small call waits for the slowest write. WAL lets readers run beside the writer and beside each other. `media_path_list` holds up nothing else, and the Library reads its list in two pages side by side (#2830, #2836). Four, because a Title's page sends several reads at once. The cost: a fifth waits. A test that traces statements sees the writer and the first reader, which reads one after another always take.
**Revisit if:** five long reads often run at once.

### What the whole Library is judged from is kept until it changes
**Chose:** `Store::read_kept` returns its last answer while every table it read is as it was. `Store::call_kept` does the same for a round that writes. SQLite's authorizer names the tables, an update hook on the writer counts changes to each, and a key holds what is not in the store, such as the Profiles.
- The engine keeps each Want's Parts and judged files this way. The Wants page, one Want and the worker's searches share one read.
- A Library page takes what is up to date and never waits. When something is out of date it reads its own rows and starts the judging, so the next page finds it.
- The hook does not see a `DELETE` with no `WHERE`, or a write by another process.

**Over:** judging every file on each request; a time limit on the answer; a list of tables kept by hand.
**Because:** opening one Want judged every Want's files to forecast its next search, about a second on a library of some hundreds of Titles. A Library mostly does not change between two requests. An answer kept for a time would show old states, and a list by hand misses a table one day.
**Revisit if:** the Parts change so often that most requests judge again.

### `/health` does not wait for the writer
**Chose:** `/health` counts a busy writer as answering. A poisoned store, or one that fails a query, still answers 503.
**Over:** a query that waits its turn on the writer.
**Because:** after a start, the choices waiting in Shadow are judged again on the writer. The readiness probe timed out behind them for minutes, and a proxy in front served 404.

### Each reader keeps 16 MB of the database in memory
**Chose:** `PRAGMA cache_size` of 16 MB on the `query_only` connections. The writer keeps SQLite's 2 MB.
**Over:** SQLite's 2 MB everywhere; 64 MB, which was no faster.
**Because:** a Library page walks the same Parts and files once a statement, and a used database scatters them over more than 2 MB. On a well-used database, reading a few hundred Titles took 49 ms with 2 MB and 36 ms with 16. The cost: up to 80 MB across the five connections.
**Revisit if:** memory is short, or a page of a larger library slows down again.

### SQLite's temporary storage is in memory
**Chose:** `PRAGMA temp_store = MEMORY`, so sorts, temporary tables and statement journals never touch a file.
**Over:** a temporary folder inside the state folder, cleaned at start and named through `SQLITE_TMPDIR`.
**Because:** the scratch image has no `/var/tmp`, `/usr/tmp` or `/tmp`, and `/` is not writable, so a spill to a file fails the statement. The largest spill is an index build at open, tens of MB. Nothing runs VACUUM.
**Revisit if:** a statement sorts or rewrites a whole large table (an export, a VACUUM). Then point `SQLITE_TMPDIR` at a folder inside the state folder.

## Indexes

A query uses an expression index only when it spells the expression exactly as the index does. Unless an entry says otherwise, the times are from a made store of 5,000 Titles, 50,000 Parts and 60,000 files.

### A media file's liveness is read from expression indexes
**Chose:** expression indexes on "not replaced and not gone" ([tables.sql](../../crates/bowerbird-library/tables.sql)).
**Over:** `replaced_by` and `gone_at` as columns (#569's objection); no index.
**Because:** without them every query reads each file's body (#615):

| Query | Reading bodies | With the indexes |
|---|---|---|
| Library page | 36 ms (20 ms with columns) | 13 ms |
| its resolution filter | 120 ms | 38 ms |
| gauges | 95 ms | 28 ms |
| a scan's paths | 48 ms | 14 ms |

**Revisit if:** EXPLAIN QUERY PLAN shows a busy `media_file` query reading the body.

### The Library's rare marks are read from partial indexes
**Chose:** `media_file_part_first` holds each Part's rows by id, so the Recently added order of every Title reads no table row. `media_file_live_not_found`, `media_file_live_unchecked` and `part_download` hold only the few rows with a mark: files marked not found, unfinished files, and Parts in a Download.
**Over:** reading every file's and Part's body for a mark few carry.
**Because:** a `title_list` page of 500 shows read 35,000 bodies for them, 15 to 32 ms per mark. With the indexes each takes under 5 ms (#2830). `media_file_live_unchecked` keeps the order of `media_file_live_bytes`, which decides the reason a Title with several unfinished files shows. The cost: a write that sets or clears a mark updates its index.
**Revisit if:** most files carry a mark.

### A Media path's Titles are counted from a third liveness index
**Chose:** `media_file_live_media_path_part`: live files by Media path with their Part, for `media_path_list`'s `held` (#516).
**Over:** the two other liveness indexes alone.
**Because:** neither has both `media_path_id` and `part_id`, so every live file's row was read: 64 ms, against 36 ms with this index. What is left is the Part join and finding the distinct pairs, which are worked out once for both counts (#781). The cost: one more index entry per file written.
**Revisit if:** `held` passes 50 ms.

### An Event's Title is read from an expression index
**Chose:** `event_title`, for `event_list`'s `title_id` (#778). It covers the Title's id wherever an Event keeps it (`title`, `want.title` or `warning.title`), then `seq`.
**Over:** a `title_id` column on `event`; no index.
**Because:** a column would change a kept table and be null on every older row, while the expression covers those too. On 200,000 Events of 0.7 KB, one Title's page took 340 ms without the index and 0.1 ms with it. Building it there took 0.2 s and 4.6 MB. The cost: the three paths are spelled out in `event_log::TITLE_ID`, in `tables.sql` and in `titleIdOf` in `Activity.tsx`. An Event kind that keeps its Title elsewhere is not found.
**Revisit if:** an Event names a Title under another key.

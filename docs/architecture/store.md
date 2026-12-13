# Store

### Each area brings its own Migrations
**Chose:** a crate with tables exports a `Migrations` (area name plus embedded SQL steps); the binary lists them in `Store::new`; `migration_version` keeps one version per area.
**Over:** one shared migrations directory, or one global `user_version`.
**Because:** parallel crates never touch the same migration file or fight over the next number. The cost: foreign keys across areas only point at tables of areas listed earlier.
**Revisit if:** areas need to migrate each other's tables.

### A newer build keeps the stored state
**Chose:** `crates/bowerbird/tests/kept_state.rs` is the guard: it starts the current binary on a Data dir captured from an older one ([fixture](../../crates/bowerbird/tests/fixtures/kept_state/README.md)) and checks it through REST. Until #569's step 7, a PR that changes a stored shape or where the store lives edits the area's SQL in place, adds no numbered migration, and re-captures the fixture with its README's command. At step 7 the fixture is captured once more and frozen; re-capturing it after that is a wipe and is agreed first. A removed or renamed key in a stored Config item or `settings.saved.yaml` must not stop a start (#568).
**Over:** numbered migrations, or no upgrade test.
**Because:** a product decision. Every store, the operator's included, is wiped once at step 7, so a migration before it keeps nothing.

### One connection behind a mutex, on the blocking pool
**Chose:** one `rusqlite::Connection` behind a `std::sync::Mutex`, every call through `spawn_blocking`.
**Over:** a connection pool (`r2d2`), or `tokio-rusqlite`.
**Because:** SQLite allows one writer anyway, and our reads are small. Twenty lines of our own beat a dependency.
**Revisit if:** a long read (a UI listing, an export) visibly stalls writes; then add read-only connections. At full size the longest hold is a scan's commit, about 210 ms (measured at 565 Titles); `bowerbird_store::sql=debug` logs such waits with their caller.

### Opened on first use
**Chose:** the file is opened and migrated by the first call, not at start.
**Over:** opening in `main`.
**Because:** a command that never touched the store created no file. Holds only until #530, since only `serve` is left (#520).
**Revisit if:** #530 lands; then the store opens in `main`.

### Append-only enforced by triggers
**Chose:** `BEFORE UPDATE` and `BEFORE DELETE` triggers on `event` that abort; the delete one only for Events less than a day old.
**Over:** a convention, or dropping the delete trigger for Retention.
**Because:** costs nothing and catches the mistake in the crate that makes it, while Retention (at least a day, `events.keep_days`) can still delete.

### Retention reads other areas' tables
**Chose:** `retention` deletes from `job`, `job_part`, `step_result` and checks `refusal` and `sink_cursor` directly.
**Over:** each area pruning its own tables.
**Because:** what may go depends on Wants, Warnings, Refusals and Sinks together; one place keeps the rules side by side. Each Part's latest Job stays, since the worker's search schedule reads it. Tests migrate the other areas' SQL by path.
**Revisit if:** an area's tables change shape often; then each area exports its own prune, as the engine already does for `release_seen` (feed.rs).

### Retention runs apart from the Engine
**Chose:** `Retention::prune`, run by the `retention` Schedule ([schedules.md](schedules.md)) in its own task.
**Over:** a step in the Engine's worker.
**Because:** a long prune never holds up Jobs.

### No Backups of its own
**Chose:** Bowerbird makes no backups; whatever backs up the machine backs up `paths.data_dir`. The state is `bowerbird.db` with its `bowerbird.db-wal` and `bowerbird.db-shm` and the Config directory (`config.dir`, default `config/`); `cache/` and `workspaces/` can be lost. Copy them with Bowerbird stopped, or from a filesystem snapshot (ZFS, btrfs, LVM) that takes all three database files at one instant. `settings.yaml` and the secrets it references live with the deployment.
**Over:** a `backup` Schedule and operations (#390 removed them).
**Because:** not core, and the machine's own backup covers it. A copy of the live database, or of its three files at different moments, can be torn.
**Revisit if:** an operator runs Bowerbird where nothing backs up the disk.

### Want operations live in the store crate
**Chose:** `want_add`, `want_list` and `want_get` sit in `bowerbird-store` next to the Want tables.
**Over:** a `bowerbird-want` crate from the start.
**Because:** today they are thin reads and writes of the store's own tables; a crate for them would be glue.
**Revisit if:** Wants gain logic beyond rows (matching, scheduling); then move them to their own area crate.

### Re-scoping reads the library's `media_file`
**Chose:** `want::rescope` queries `media_file` to tell a skipped Part with a file (`available`) from one without.
**Over:** passing the answer in, or a column on `part`.
**Because:** one `EXISTS` beats plumbing; the binary always migrates the library area.
**Revisit if:** the store must run without the library area.

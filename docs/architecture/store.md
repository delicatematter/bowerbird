# Store

### Each area brings its own Migrations
**Chose:** a crate with tables exports a `Migrations` (area name plus embedded SQL steps); the binary lists them in `Store::new`; `migration_version` keeps one version per area.
**Over:** one shared migrations directory, or one global `user_version`.
**Because:** parallel crates never touch the same migration file or fight over the next number. The cost: foreign keys across areas only point at tables of areas listed earlier.
**Revisit if:** areas need to migrate each other's tables.

### One connection behind a mutex, on the blocking pool
**Chose:** one `rusqlite::Connection` behind a `std::sync::Mutex`, every call through `spawn_blocking`.
**Over:** a connection pool (`r2d2`), or `tokio-rusqlite`.
**Because:** SQLite allows one writer anyway, and our reads are small. Twenty lines of our own beat a dependency.
**Revisit if:** a long read (a UI listing, an export) visibly stalls writes; then add read-only connections.

### Opened on first use
**Chose:** the file is opened and migrated by the first call, not at start.
**Over:** opening in `main`.
**Because:** the registry is built for every command, so `--help` or a `--server` call would otherwise create a database in the working directory.
**Revisit if:** `serve` should fail at start on a bad path; open eagerly there.

### Append-only enforced by triggers
**Chose:** `BEFORE UPDATE` and `BEFORE DELETE` triggers on `event` that abort.
**Over:** a convention.
**Because:** costs nothing and catches the mistake in the crate that makes it. Pruning old Events will have to drop the triggers in a migration, on purpose.

### Want operations live in the store crate
**Chose:** `want_add`, `want_list` and `want_get` sit in `bowerbird-store` next to the Want tables.
**Over:** a `bowerbird-want` crate from the start.
**Because:** today they are thin reads and writes of the store's own tables; a crate for them would be glue.
**Revisit if:** Wants gain logic beyond rows (matching, scheduling); then move them to their own area crate.

### Re-scoping reads the library's `media_file`
**Chose:** `want::rescope` queries `media_file` to tell a skipped Part with a file (`available`) from one without.
**Over:** passing the answer in, or a column on `part`.
**Because:** one `EXISTS` beats plumbing; the binary always migrates the library area. The cost: store tests that re-scope create the table themselves.
**Revisit if:** the store must run without the library area.

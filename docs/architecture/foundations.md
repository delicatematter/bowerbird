# Foundations

Decisions taken before any code, 2026-12-11.

### Rhai for scripting
**Chose:** Rhai for indexer, rule and processor scripts.
**Over:** Luau through `mlua`.
**Because:** Rhai is pure Rust, so no C++ is compiled into the binary, and it has no I/O of its own to sandbox away. The project picked it.
**Revisit if:** agents write Rhai noticeably worse than they would Lua.

### Want, Title, Part
**Chose:** `Want` (the standing request), `Title` (the film or show), `Part` (each thing to acquire).
**Over:** `Request`, `Item`, `Unit`, `Piece`.
**Because:** `Request` collides with the HTTP type in every handler, `Item` with `Iterator::Item`, `Piece` with BitTorrent pieces.

### A Want's state is derived from its Parts
**Chose:** only `pending`, `paused` and `cancelled` are stored; the rest is computed.
**Over:** storing a state at both levels.
**Because:** two stored states drift apart.
**Superseded:** a Want has no state now; see "A Want exists only while something is missing" in [model.md](model.md).

### Copy files with `copy_file_range` in record-aligned rounds
**Chose:** call `copy_file_range` directly, the whole file in one call or in rounds that are a multiple of 1 GiB, and test the result against the pool's clone counters.
**Over:** the language's standard copy.
**Because:** ZFS shares blocks only when a round starts on a record boundary and covers whole records. Go's standard copy asks in rounds of 2 GiB − 4 KiB; measured on ZFS, that silently made full copies (3 GiB: 1968 ms copied versus 15 ms shared), with no error to notice. Whole-file `FICLONE` fails between datasets with `EXDEV`.
**Revisit if:** the kernel, ZFS or the copy path changes. Re-measure first; Rust's standard copy is unverified.

### SQLite holds state, never cache
**Chose:** one SQLite file for state; memory for short-lived caches; expiring files for anything fetched from outside.
**Over:** caching in the database.
**Because:** the database stays small and safe to back up, and a cache can be deleted without thought.

### Config is files, not database rows
**Chose:** declarative files as the source of truth, changed through one checked write (`settings_save`).
**Over:** settings edited in a UI and stored in the database.
**Because:** agents manage it; they need validation and history, and humans only need to read it.

### One operation registry
**Chose:** define each capability once and expose it as REST and MCP.
**Over:** hand-written surfaces.
**Because:** agents are the main users, so the MCP surface must never lag the others.

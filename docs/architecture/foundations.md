# Foundations

Decisions taken before any code, 2026-12-11.

### Rhai for scripting
**Chose:** Rhai for Indexer scripts.
**Over:** Luau through `mlua`.
**Because:** Rhai is pure Rust, so no C++ is compiled into the binary, and it has no I/O of its own to sandbox away. The project picked it.
**Revisit if:** agents write Rhai noticeably worse than they would Lua.

### Want, Title, Part
**Chose:** `Want` (the standing request), `Title` (the film or show), `Part` (each thing to acquire).
**Over:** `Request`, `Item`, `Unit`, `Piece`.
**Because:** `Request` collides with the HTTP type in every handler, `Item` with `Iterator::Item`, `Piece` with BitTorrent pieces.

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

# Model

### Rowid ids for state, string ids for config
**Chose:** `i64` newtypes for rows (`WantId`, `PartId`, …); `String` newtypes for things defined in config files (`IndexerId`, `ProfileId`, `LibraryId`).
**Over:** UUIDs everywhere.
**Because:** SQLite rowids are free and readable in an agent transcript; config authors already name their Indexers and Profiles.
**Revisit if:** rows must be created outside this process and merged.

### Model types live in core
**Chose:** `Want`, `Title`, `Part`, `Kind`, `Scope`, the states and `Event` in `bowerbird-core`, with no SQL; `bowerbird-store` maps them to rows.
**Over:** a separate `bowerbird-model` crate, or the types inside the store crate.
**Because:** nearly every crate needs them, and every crate already depends on core; a model crate would be a second dependency everyone carries. Keeping rusqlite out of core means a parser or metadata crate never compiles SQLite.
**Revisit if:** core grows past ids, the registry and plain model data.

### A Title row from the moment a Want is added
**Chose:** `want_add` creates the Title from the name, year and Kind given, and the Want is `pending` until a metadata source confirms it.
**Over:** a nullable `want.title_id` with the request text on the Want.
**Because:** one join path and no nullable Title anywhere; matching only fills in or merges the Title.
**Revisit if:** two Wants for the same film leave duplicate Titles that merging cannot clean up.

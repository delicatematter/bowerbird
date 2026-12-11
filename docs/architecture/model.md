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
**Chose:** `want_add` reuses the same Title (next entry) or creates one from the name, year and Kind given, and the Want is `pending` until a metadata source confirms it. Match moves the Want onto an older Title its metadata names and drops the empty one.
**Over:** a nullable `want.title_id` with the request text on the Want.
**Because:** one join path and no nullable Title anywhere; matching only fills in or merges the Title.
**Revisit if:** two Wants for the same film leave duplicate Titles that merging cannot clean up.

### One test for "the same Title"
**Chose:** `bowerbird_store::want::is_same` (private) for `want_add`, match and `library_scan`: a TMDB, IMDb or TVDB id both sides carry decides alone; otherwise same Kind, same year and names equal under `want::comparable`. Only films are reused.
**Over:** name alone, or refusing a Want whose film is already on disk.
**Because:** an id survives translated and retitled names; without one, the year is all that tells remakes apart, so a Want without a year reuses nothing until match supplies it. Reusing keeps the adopted file and Part, so the Want is fulfilled instead of searching for a film the Library holds. Shows are not reused because Part state is per Title (see the Scope entry): a second Want, even one added after cancelling the first, would inherit the first one's `skipped` Parts.
**Revisit if:** show adoption lands; reusing a show's Title needs its Parts re-resolved against the new Want's Scope.

### Scope is stored as Part states
**Chose:** Parts outside a Want's Scope are `skipped` in `part.state`; `Announced` only matters when a Part is added or the Scope changes, so it is never stored. Re-scoping recomputes the real state of a Part leaving `skipped` (a media file, else its release dates).
**Over:** keeping the real state and filtering by Scope wherever Parts are read.
**Because:** every reader (Want state, Search, upgrades) already ignores `skipped`; a filter has to be remembered in each. The cost: a Part's state before it was skipped is lost, so `needs_help` comes back as `missing`.
**Revisit if:** two Wants share one Title, since Part state is per Title.

### A Selection names Parts by season and number
**Chose:** `PartNumber {season, number}` in a Selection.
**Over:** `PartId`s.
**Because:** a Want can be scoped when it is added, before any Part exists, and agents speak S01E04.
**Revisit if:** a Kind without season numbering (anime, daily shows) needs choosing single Parts.

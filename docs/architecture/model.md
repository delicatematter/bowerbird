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
**Revisit if:** duplicate Titles appear that merging cannot clean up.

### One test for "the same Title"
**Chose:** `bowerbird_store::want::is_same` (private) for `want_add`, match and `library_scan`: a TMDB, IMDb or TVDB id both sides carry decides alone; otherwise the same year and names equal under `bowerbird_core::title::comparable`. Show Kinds count as one, and a show's year counts only when both sides have one. A Want reuses the Title, film or show, whatever cancelled Wants held it, and sets its Kind.
**Over:** name alone, refusing a Want whose Title is already on disk, or a fresh show Title per Want.
**Because:** an id survives translated and retitled names; without one, the year is all that tells remakes apart, so a film Want without a year reuses nothing until match supplies it. Reusing keeps the adopted files and Parts, so the Want is fulfilled instead of searching for what the Library holds; a fresh show Title would download every episode again into the same folders. A scan can only guess a show's Kind, and Sonarr's default folder name has no year.
**Revisit if:** remade shows whose folders carry no year get merged.

### One Want not cancelled per Title
**Chose:** `want_add` and match refuse a Want for a Title another Want not cancelled holds, in any Library, pointing at `want_rescope` or a cancel. Match applies the Want's Scope to every Part the Title already has, so a cancelled Want's `skipped` Parts take the new Scope.
**Over:** several Wants not cancelled whose Scopes add up per Part, the oldest Want's Profile deciding.
**Because:** Part state, Scope included, is per Title (next entry). Adding up Scopes needs to know when each Part was announced to each Want, or a Want's `future` episodes get skipped when another Want changes; and a second Library would share the first one's files, so it would never get its own copy. A pending Want only shows to be the same at match (no ids, a misspelt name), so match refuses too and the Want stays pending with the reason for an agent.
**Revisit if:** people want one show in two Libraries, or two Profiles for one film.

### Scope is stored as Part states
**Chose:** Parts outside a Want's Scope are `skipped` in `part.state`; `Announced` only matters when a Part is added or the Scope changes, so it is never stored. Re-scoping recomputes the real state of a Part leaving `skipped` (a media file, else its release dates).
**Over:** keeping the real state and filtering by Scope wherever Parts are read.
**Because:** every reader (Want state, Search, upgrades) already ignores `skipped`; a filter has to be remembered in each. The cost: a Part's state before it was skipped is lost, so `needs_help` comes back as `missing`.
**Revisit if:** two Wants not cancelled need to share one Title (see "One Want not cancelled per Title").

### A Selection names Parts by season and number
**Chose:** `PartNumber {season, number}` in a Selection.
**Over:** `PartId`s.
**Because:** a Want can be scoped when it is added, before any Part exists, and agents speak S01E04.
**Revisit if:** a Kind without season numbering (anime, daily shows) needs choosing single Parts.

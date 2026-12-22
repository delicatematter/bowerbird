# Model

### Entity ids: prefix plus time-sorted text
**Chose:** every stored row gets `<entity>_<17 base-62 characters>` (`want_h9F30sfGp2yTnMpq0`) from one generator, `bowerbird_core::id`: 8 characters of milliseconds, then 9 random ones that count up within a millisecond. The alphabet is in ASCII order, so SQLite TEXT, Rust `Ord` and creation order agree. Things defined in config keep their names.
**Over:** SQLite rowids; UUIDs; ULID's 26-character Crockford form.
**Because:** invariant 2. A prefix makes a pasted id self-describing and lets each newtype refuse another entity's id; sorting by time keeps `ORDER BY id` meaning "oldest first". Counting up inside a process keeps its ids unique and ordered without a lock on the database. The event log orders by its own `seq`, not by id, so a Sink's cursor never skips an Event committed after one with a later id. Jobs, Refusals and Media files still order by id, so a wall clock stepping back across a restart sorts newer rows before older ones; rare, and only display order and which Job counts as the last success for needs_help suffer.

### A Release id is a hash of Tracker and name
**Chose:** `ReleaseId::of`: SHA-256 of the Tracker's id and the file name as the site gives it, the first 101 bits in base 62. The Tracker is in the hash because a name is only unique on one Tracker: two Trackers can list different uploads under one name. So the same upload on two Trackers gets two ids, which is why Refusals still match by name across Trackers, plus the client's info hash; the row carries the Release id too.
**Over:** the info hash, or a hash of the link.
**Because:** the same Release has the same id in Search results, on a Job, in a Refusal and in Events without storing anything, and the name is known before the client is asked. The info hash is only known for some Releases and only after the client has the file; links carry API keys and change. The cost: two different uploads with the same name on one Tracker share an id. That is rare, since trackers refuse duplicate names, and a Refusal that matches both errs toward skipping.
**Revisit if:** a Tracker lists distinct uploads under one name.

### Model types live in core
**Chose:** `Want`, `Title`, `Part`, `Kind`, `Scope`, the states and `Event` in `bowerbird-core`, with no SQL; `bowerbird-wants` maps them to rows.
**Over:** a separate `bowerbird-model` crate, or the types inside the store crate.
**Because:** nearly every crate needs them, and every crate already depends on core; a model crate would be a second dependency everyone carries. Keeping rusqlite out of core means a parser or metadata crate never compiles SQLite.
**Revisit if:** core grows past ids, the registry and plain model data.

### A Title row from the moment a Want is added
**Chose:** `want_add` reuses the same Title (next entry) or creates one from the name, year and Kind given, and the Want is not `matched` until a metadata source confirms it. Match moves the Want onto an older Title its metadata names and drops the empty one.
**Over:** a nullable `want.title_id` with the request text on the Want.
**Because:** one join path and no nullable Title anywhere; matching only fills in or merges the Title.
**Revisit if:** duplicate Titles appear that merging cannot clean up.

### One test for "the same Title"
**Chose:** `bowerbird_wants::want::is_same` (private) for `want_add`, match and `library_scan`: a TMDB, IMDb or TVDB id both sides carry decides alone; otherwise the same year and names equal under `bowerbird_core::title::comparable_without_year`, which drops a trailing "(2018)" that repeats the year. Show Kinds count as one, and a show's year counts only when both sides have one. A Want reuses the Title, film or show, whatever Wants held it before, and sets its Kind.
**Over:** name alone, refusing a Want whose Title is already on disk, or a fresh show Title per Want.
**Because:** an id survives translated and retitled names; without one, the year is all that tells remakes apart, so a film Want without a year reuses nothing until match supplies it. Reusing keeps the adopted files and Parts, so the Want is fulfilled instead of searching for what the Library holds; a fresh show Title would download every episode again into the same folders. A scan can only guess a show's Kind, and Sonarr's default folder name has no year. TheTVDB adds the year to a name it shares with an older show; the folder parses without it.
**Revisit if:** remade shows whose folders carry no year get merged.

### One Want per Title
**Chose:** a `UNIQUE` `want.title_id`; `want_add` for a Title with a Want widens that Want's Scope to the union of the old and the asked (and changes the Title's Profile) instead of refusing, which reopens it when done or canceled. Widening only moves Parts out of `skipped`. Match onto a Title that already has a Want is refused. Match applies the Want's Scope to every Part the Title already has.
**Over:** several Wants whose Scopes add up per Part.
**Because:** Part state, Scope included, is per Title (see "Scope is stored as Part states"). Adding up Scopes needs to know when each Part was announced to each Want. A Want not yet matched only shows to be the same at match (no ids, a misspelled name), so match refuses there and the reason waits for an agent.
**Revisit if:** people want two Profiles for one film.

### New episodes join the one Want
**Chose:** `future` is stored on the Want. A Want whose Scope may still grow (`Scope::closed`) stays while everything is held, and a refresh adds the new Parts to it. A Title with no Want takes no new Part. A done Want stays, and so does a canceled one: its Scope is empty (`Scope::nothing`), its held Parts stay `available` and the rest go `skipped`. A Want deleted before Wants stayed answers `want_get` from its last `want_fulfilled` or `want_canceled`. The Profile stays on the Title. Jobs keep `title_id` and a nullable `want_id` with no foreign key, as history.
**Over:** `follow` on the Title, with a fresh Want for each batch of new episodes.
**Because:** the project (#1057): one show has one Want for life, so its Scope keeps what was asked, past seasons included, and its id stays.
**Revisit if:** people want two Profiles for one show.

### Done is read; `done_at` marks it for SQL
**Chose:** a Want reads In Library from its Scope, Parts and the Title's `status` at read (`WantState::of`). `fulfill` sets `WantRecord.done_at`, logging `want_fulfilled`, and clears it, logging `want_changed` `reopened`. `want_list`, the `bowerbird_wants` gauges, retention, `still_wanted` and the match loop read open Wants (`open_want!`: no `done_at`, and a Scope that is not empty), so done ones lag until the next `fulfill`. A Part the source dropped is a flag on the Part (`dropped`), set and cleared by each refresh.
**Over:** a stored state; marking a dropped Part `skipped`.
**Because:** a stored state goes stale whenever a Part, the status or the Scope moves; a stale `done_at` only delays an Event and a list. `skipped` means outside the Scope, and the next `apply_scope` would move it back (#1045).
**Revisit if:** something must act the moment a Want becomes done, outside the callers of `fulfill`.

### "Still wanted?" is a Warning, not a state
**Chose:** after `schedules.ask_if_still_wanted_after` (default `180d`, counted in whole days) with nothing found for Parts that are out, the worker raises one `still_wanted` Warning per Want; searching continues. `keep` restarts the clock from the answer, `cancel` cancels. A Warning is its own table and Events, answered and then deleted; it names a Title, maybe a Want, and Parts; a `scan_refused` names a Media path instead (library.md).
**Over:** a `stuck` Want state, or a flag on the Want.
**Because:** a Warning only asks; it has to outlive the thing it is about being looked at and be reusable (#190 raises one for files that disappeared). `needs_help` stays a fact about a Part.
**Revisit if:** Warnings pile up unanswered and need expiry.

### Removing a Title deletes its files by default
**Chose:** `title_remove` marks the Title `removed_at`, cancels its Want, hides it and stops scans adopting it again; its media files are deleted unless `storage.delete_files_of_removed_titles` is off (default on, #2793). A saved value wins. Shadow refuses a deleting removal. `want_add` for it clears the mark.
**Over:** deleting the rows, or keeping files by default and asking per removal.
**Because:** deleting rows would let the next scan adopt the files again; people removing a Title expect the space back, and one setting beats a question on every removal. The Guard still refuses files it cannot prove are the Title's.
**Revisit if:** a removal deletes a file someone wanted.

### Scope is stored as Part states
**Chose:** Parts outside a Want's Scope are `skipped` in `part.state`; `Announced` only matters when a Part is added or the Scope changes, so it is never stored. Re-scoping recomputes the real state of a Part leaving `skipped` (a media file, else its release dates).
**Over:** keeping the real state and filtering by Scope wherever Parts are read.
**Because:** every reader (Want state, Search, upgrades) already ignores `skipped`; a filter has to be remembered in each. The cost: a Part's state before it was skipped is lost, so `needs_help` comes back as `missing`.
**Revisit if:** two Wants need to share one Title (see "One Want per Title").

### A Selection names whole seasons
**Chose:** a Selection is every Part, or season numbers (and `seasonless`). An ask naming single episodes is refused. A stored `parts` list is read and dropped; `whole_seasons::round_down` rewrites those Wants once at open: a season wanted in every episode stays, one wanted in part goes, its files stay.
**Over:** single Part numbers beside the seasons (what ran before); rounding up to the whole season; leaving the stored lists to be read forever.
**Because:** a product decision. Rounding up would download what nobody asked for. A list read forever keeps the per-episode code. Season numbers, not ids: a Want can be scoped before any Part exists.
**Revisit if:** people need one episode of a season often enough to ask for it.

### Specials are opt-in, by a flag on Scope
**Chose:** `Scope::specials` (default off) lets season 0 into `"all"` and `future`; a chosen season 0 counts regardless. An Import maps Sonarr's every season monitored, season 0 too, to `"all"` with `specials`, and season 0 unmonitored to plain `"all"`.
**Over:** making `"all"` mean seasons 1 and up with no way back but listing season 0; a Selection variant.
**Because:** specials are mostly extras, and trackers rarely carry them, so a whole-show request kept them missing forever. A flag keeps `"all"` for the common case, and the old meaning is one field away.
**Revisit if:** people ask for specials on most shows.

### "Locked" is a flag beside the Profile
**Chose:** `title.locked`: its held files are never replaced. `title_set` sets the Profile and Locked apart, each leaving the other, so the Title page shows them as two controls (#1802); `title.locked_chosen` marks one a person set, which an Import then leaves alone. `want_add` keeps it (#1898), because an ask names Parts and a Profile, not whether held files may be replaced. An Import sets it with no Profile for what Radarr or Sonarr hold unmonitored, and beside the mapped Profile for a quality profile with upgrades off, so missing Parts are still fetched ([import.md](import.md)).
**Over:** a `profile_decided` flag that also marks a chosen Profile; a reserved Profile id meaning none.
**Because:** a Title with a Profile is already safe from the adopted one, so the only state missing was "none, on purpose". A reserved id would leak into every place that compiles or lists Profiles. A Profile says what to fetch; Locked says to keep what is held, and an Import needs both (#1780).
**Revisit if:** something must tell a Profile a person chose from one a scan gave.

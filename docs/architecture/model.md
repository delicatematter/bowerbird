# Model

This doc says what a Want, a Title and a Part are, when two asks are about the same Title, and when a Want is done. Read it before you change those types, their ids, a Scope, or what an ask, a cancel or a removal does. Without it, a change easily makes a second Title for one film, downloads episodes the Library already holds, or stores a state that goes stale. How these are stored and read is in [wants.md](wants.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/model-dark.svg">
  <img src="../diagrams/model-light.svg" alt="An ask finds the same Title by id, or by name and year, and otherwise makes a new one. The Title has one Want, whose Scope grows by the ask. The Scope splits the Parts: those inside are searched for until held, those outside are skipped. With every Part held the Want is done, and stays open for new episodes when its Scope can grow.">
</picture>

A Want is the standing request. It points at one Title, the film or show. A Title has Parts: one for a film, one per episode of a show. The Want's Scope says which Parts are asked for. The Profile sits on the Title and says which quality is wanted.

## Names and ids

### Want, Title, Part
**Chose:** `Want` (the standing request), `Title` (the film or show), `Part` (each thing to acquire).
**Over:** `Request`, `Item`, `Unit`, `Piece`.
**Because:** `Request` collides with the HTTP type in every handler, `Item` with `Iterator::Item`, `Piece` with BitTorrent pieces.

### Entity ids: prefix plus time-sorted text
**Chose:** every stored row gets `<entity>_<17 base-62 characters>` (`want_h9F30sfGp2yTnMpq0`) from one generator, `bowerbird_core::id`. 8 characters are milliseconds, then 9 are random and count up within a millisecond. The alphabet is in ASCII order, so SQLite TEXT, Rust `Ord` and creation order agree. Things defined in Config keep their names.
**Over:** SQLite rowids; UUIDs; ULID's 26-character Crockford form.
**Because:** invariant 2. A prefix makes a pasted id say what it is, and lets each newtype refuse another entity's id. Sorting by time keeps `ORDER BY id` meaning "oldest first". Counting up inside a process keeps ids unique and ordered without a lock on the database.

The event log orders by its own `seq`, not by id, so a Sink's cursor never skips an Event committed after one with a later id. Jobs, Refusals and Media files order by id. A wall clock that steps back across a restart sorts their newer rows before older ones. That is rare, and only display order and which Job counts as a Part's last suffer.

### A Release id is a hash of Tracker and name
**Chose:** `ReleaseId::of`: SHA-256 of the Tracker's id and the file name as the site gives it, the first 101 bits in base 62.
**Over:** the info hash; a hash of the link.
**Because:** the same Release has the same id in Search results, on a Job, in a Refusal and in Events with nothing stored, and the name is known before the client is asked. The info hash is known only for some Releases and only after the client has the file. Links carry API keys and change.

A name is unique only on one Tracker, so the Tracker is in the hash. The same upload on two Trackers then has two ids, which is why Refusals still match by name across Trackers, and by the client's info hash. The cost: two different uploads with one name on one Tracker share an id. That is rare, since trackers refuse duplicate names, and a Refusal that matches both errs toward skipping.
**Revisit if:** a Tracker lists distinct uploads under one name.

### Model types live in core
**Chose:** `Want`, `Title`, `Part`, `Kind`, `Scope`, the states and `Event` in `bowerbird-core`. The store sits there too, behind the `sqlite` feature. `bowerbird-wants` maps them to rows.
**Over:** a separate `bowerbird-model` crate; the types inside the store crate.
**Because:** nearly every crate needs them, and every crate already depends on core. The feature keeps a crate that only parses or matches from compiling SQLite by itself.
**Revisit if:** core grows past ids, the registry and plain model data.

## One Title, one Want

### A Title row from the moment a Want is added
**Chose:** `title_create` reuses the same Title (next entry) or creates one from the name, year and Kind given. The Want is not `matched` until a metadata source confirms it. A match moves the Want onto an older Title its metadata names and drops the empty one.
**Over:** a nullable `want.title_id` with the request text on the Want.
**Because:** there is one join path and no missing Title anywhere. Matching only fills in or merges the Title.
**Revisit if:** duplicate Titles appear that merging cannot clean up.

### One test for "the same Title"
**Chose:** `is_same` in `want.rs`, for `title_create`, match and `library_scan`:
1. A TMDB, IMDb or TVDB id both sides carry decides alone.
2. Without one, the year must be equal and the names must be equal under `bowerbird_core::title::comparable_without_year`, which drops a trailing "(2018)" that repeats the year. A show's year counts only when both sides have one.
3. Show Kinds count as one.

A Want reuses the Title, film or show, whatever Wants held it before, and sets its Kind.
**Over:** name alone; refusing a Want whose Title is already on disk; a new show Title per Want.
**Because:**
- An id outlasts translated and changed names. Without one, only the year tells remakes apart, so a film Want without a year reuses nothing until a match gives it.
- Reusing keeps the adopted files and Parts, so the Want is fulfilled by what the Library holds. A new show Title would download every episode again into the same folders.
- A scan can only guess a show's Kind, and Sonarr's default folder name has no year. TheTVDB adds the year to a name it shares with an older show, and the folder parses without it.

**Revisit if:** remade shows whose folders carry no year get merged.

### One Want per Title
**Chose:** a `UNIQUE` `want.title_id`. `title_create` for a Title with a Want widens its Scope to the union of the old and the asked, and changes the Title's Profile. That reopens a done or canceled Want. Widening only moves Parts out of `skipped`. A match applies the Want's Scope to every Part the Title already has. A match onto a Title that already has a Want is refused.
**Over:** several Wants whose Scopes add up per Part.
**Because:** Part state, Scope included, is per Title ([below](#scope-is-stored-as-part-states)). Adding up Scopes would need to know when each Part was announced to each Want. A Want not yet matched, with no ids or a misspelled name, shows to be the same only at the match, so the match refuses there and the reason waits for an answer.
**Revisit if:** people want two Profiles for one film or show.

### New episodes join the one Want
**Chose:** `future` is stored on the Want. A Want whose Scope may still grow (`Scope::closed`) stays while everything is held, and a refresh adds the new Parts to it. A Title with no Want takes no new Part.
- A done Want stays, and so does a canceled one. A canceled one's Scope is empty (`Scope::nothing`), its held Parts stay `available` and the rest go `skipped`.
- `title_read` finds the Title of a Want deleted before Wants stayed by that Want's id, from its last `title.completed` or `title.request_canceled`.
- The Profile stays on the Title. Jobs keep `title_id` and a nullable `want_id` with no foreign key, as history.

**Over:** `follow` on the Title, with a new Want for each batch of new episodes.
**Because:** one show has one Want for life, so its Scope keeps what was asked, past seasons included, and its id stays.

## What a Scope says

### Scope is stored as Part states
**Chose:** Parts outside a Want's Scope are `skipped` in `part.state`. `Announced` only matters when a Part is added or the Scope changes, so it is never stored. Re-scoping works out the real state of a Part leaving `skipped`: a media file, else its release dates.
**Over:** keeping the real state and filtering by Scope wherever Parts are read.
**Because:** every reader (Want state, Search, upgrades) already ignores `skipped`. A filter has to be remembered in each.
**Revisit if:** two Wants need to share one Title.

### A Selection names whole seasons
**Chose:** a Selection is every Part, or season numbers (and `seasonless`). An ask naming single episodes is refused. A stored `parts` list is read and dropped: `whole_seasons::round_down` rewrites those Wants once at open. A season wanted in every episode stays. One wanted in part goes, and its files stay.
**Over:** single Part numbers beside the seasons; rounding up to the whole season; leaving the stored lists to be read forever.
**Because:** people ask for a full season or nothing. Rounding up would download what nobody asked for, and a list read forever keeps the per-episode code. They are season numbers, not ids, since a Want can be scoped before any Part exists.
**Revisit if:** people need one episode of a season often enough to ask for it.

### Specials are opt-in, by a flag on Scope
**Chose:** `Scope::specials` (default off) lets season 0 into `"all"` and `future`. A chosen season 0 counts regardless. An Import maps Sonarr's every season monitored, season 0 too, to `"all"` with `specials`, and season 0 unmonitored to plain `"all"`.
**Over:** making `"all"` mean seasons 1 and up with no way back but listing season 0; a Selection variant.
**Because:** specials are mostly extras, and trackers rarely carry them, so a whole-show request kept them missing forever.
**Revisit if:** people ask for specials on most shows.

## The end of a Want

### Done is read; `done_at` marks it for SQL
**Chose:** a Want reads In Library from its Scope, Parts and the Title's `status` at read (`WantState::of`). `fulfill` sets `WantRecord.done_at`, logging `title.completed`, and clears it, logging `title.reopened`. SQL reads open Wants by it (`open_want!`: no `done_at`, and a Scope that is not empty): `title_list_wanted`, the `bowerbird_wants` gauges, Retention, `still_wanted` and the match loop. So done ones lag until the next `fulfill`. A Part the source dropped is a flag on the Part (`dropped`), set and cleared by each refresh.
**Over:** a stored state; marking a dropped Part `skipped`.
**Because:** a stored state goes stale whenever a Part, the status or the Scope moves. A stale `done_at` only delays an Event and a list. `skipped` means outside the Scope, and the next `apply_scope` would move it back.
**Revisit if:** something must act the moment a Want becomes done, outside the callers of `fulfill`.

### "Still wanted?" is a Warning, not a state
**Chose:** after `schedules.ask_if_still_wanted_after` (default `180d`, counted in whole days) with nothing found for Parts that are out, the worker raises one `still_wanted` Warning per Want. Searching continues. `keep` restarts the clock from the answer, `cancel` cancels. A Warning is its own table and Events, answered and then deleted. It names a Title, maybe a Want, and Parts; a `scan_refused` names a Media path instead ([library.md](library.md)).
**Over:** a `stuck` Want state; a flag on the Want.
**Because:** a Warning only asks. It has to stay after the Want is looked at, and be reusable: a scan raises one for files that disappeared.
**Revisit if:** Warnings pile up unanswered and need expiry.

### Removing a Title deletes its files by default
**Chose:** `title_delete` marks the Title `removed_at`, cancels its Want, hides it and stops scans adopting it again. Its media files are deleted unless `storage.delete_files_of_removed_titles` is off (default on). Shadow refuses a removal that deletes. `title_create` for the Title clears the mark.
**Over:** deleting the rows; keeping files by default and asking per removal.
**Because:** deleting rows would let the next scan adopt the files again. People who remove a Title expect the space back, and one setting beats a question on every removal. The Guard still refuses files it cannot prove are the Title's.
**Revisit if:** a removal deletes a file someone wanted.

### Keep and the marks for cleanup are not in the Title's body
**Chose:** a table of their own, `cleanup` ([automations.md](automations.md#marks-are-rows-of-their-own-one-for-a-title-and-one-for-each-season)).
**Because:** a refresh writes the body whole, and a season has no body.

### "Locked" is a flag beside the Profile
**Chose:** `title.locked`: no upgrades, as BEHAVIORS.md 2.10 defines it. `title_set_profile` sets the Profile and `title_update` Locked, each leaving the other, so the Title page shows two controls. `title.locked_chosen` marks one a person set, which an Import then leaves alone. `title_create` keeps it, because an ask names Parts and a Profile, not whether held files may be replaced. An Import sets it only for what Radarr or Sonarr hold unmonitored, with no Profile ([import.md](import.md)).
**Over:** a `profile_decided` flag that also marks a chosen Profile; a reserved Profile id meaning none.
**Because:** a Profile says what to download, Locked says not to upgrade what is held, and a person needs both. A reserved id would leak into every place that compiles or lists Profiles.
**Revisit if:** something must tell a Profile a person chose from one a scan gave.

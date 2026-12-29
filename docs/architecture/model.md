# Model

This doc says what a want, a title and a part are, when two asks are about the same title, and when a want is done. Read it before you change those types, their ids, a scope, or what an ask, a cancel or a removal does. Without it, a change easily makes a second title for one film, downloads episodes the library already holds, or stores a state that goes stale. How these are stored and read is in [wants.md](wants.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/model-dark.svg">
  <img src="../diagrams/model-light.svg" alt="An ask finds the same title by id, or by name and year, and otherwise makes a new one. The title has one want, whose scope grows by the ask. The scope splits the parts: those inside are searched for until held, those outside are skipped. With every part held the want is done, and stays open for new episodes when its scope can grow.">
</picture>

A want is the standing request. It points at one title, the film or show. A title has parts: one for a film, one per episode of a show. The want's scope says which parts are asked for. The profile sits on the title and says which quality is wanted.

## Names and ids

### Want, title, part
**Chose:** `Want` (the standing request), `Title` (the film or show), `Part` (each thing to acquire).
**Over:** `Request`, `Item`, `Unit`, `Piece`.
**Because:** `Request` collides with the HTTP type in every handler, `Item` with `Iterator::Item`, `Piece` with BitTorrent pieces.

### Entity ids: prefix plus time-sorted text
**Chose:** every stored row gets `<entity>_<17 base-62 characters>` (`want_h9F30sfGp2yTnMpq0`) from one generator, `bowerbird_core::id`. 8 characters are milliseconds, then 9 are random and count up within a millisecond. The alphabet is in ASCII order, so SQLite TEXT, Rust `Ord` and creation order agree. Things defined in config keep their names.
**Over:** SQLite rowids; UUIDs; ULID's 26-character Crockford form.
**Because:** invariant 2. A prefix makes a pasted id say what it is, and lets each newtype refuse another entity's id. Sorting by time keeps `ORDER BY id` meaning "oldest first". Counting up inside a process keeps ids unique and ordered without a lock on the database.

The event log orders by its own `seq`, not by id, so a sink's cursor never skips an event committed after one with a later id. Jobs, refusals and media files order by id. A wall clock that steps back across a restart sorts their newer rows before older ones. That is rare, and only display order and which job counts as a part's last suffer.

### A release id is a hash of tracker, name and the site's own id
**Chose:** `ReleaseId::with_site_id`: SHA-256 of the tracker's id, the file name as the site gives it and, when the site gives one, its own id of the torrent (`site_id`). The first 101 bits in base 62. The code calls this rule C.
**Over:** the info hash; a hash of the link; tracker and name alone; tracker and `site_id` alone.
**Because:** the same release has the same id in search results, on a job, in a refusal and in events with nothing stored, and the name is known before the client is asked. The info hash is known only for some releases and only after the client has the file. Links carry API keys and change. By name alone, a new upload under an old name reads as already seen. By `site_id` alone, a renamed torrent keeps its old verdict, and a reused id hides a new torrent for 14 days.

A name is unique only on one tracker, so the tracker is in the hash. The same upload on two trackers then has two ids, which is why refusals still match by name across trackers, and by the client's info hash. The cost: where the site gives no id, two uploads with one name share one, and a refusal that matches both errs toward skipping.
**Revisit if:** a site changes the id of the same torrent.

### Model types live in core
**Chose:** `Want`, `Title`, `Part`, `Kind`, `Scope`, the states and `Event` in `bowerbird-core`. The store sits there too, behind the `sqlite` feature. `bowerbird-wants` maps them to rows.
**Over:** a separate `bowerbird-model` crate; the types inside the store crate.
**Because:** nearly every crate needs them, and every crate already depends on core. The feature keeps a crate that only parses or matches from compiling SQLite by itself.
**Revisit if:** core grows past ids, the registry and plain model data.

## One title, one want

### A title row from the moment a want is added
**Chose:** `title_create` reuses the same title (next entry) or creates one from the name, year and kind given. The want is not `matched` until a metadata source confirms it. A match moves the want onto an older title its metadata names and drops the empty one.
**Over:** a nullable `want.title_id` with the request text on the want.
**Because:** there is one join path and no missing title anywhere. Matching only fills in or merges the title.
**Revisit if:** duplicate titles appear that merging cannot clean up.

### One test for "the same title"
**Chose:** `is_same` in `want.rs`, for `title_create`, match and `library_scan`:
1. A TMDB, IMDb or TVDB id both sides carry decides alone.
2. Without one, the year must be equal and the names must be equal under `bowerbird_core::title::comparable_without_year`, which drops a trailing "(2018)" that repeats the year. A show's year counts only when both sides have one.

A want reuses the title, film or show, whatever wants held it before.
**Over:** name alone; refusing a want whose title is already on disk; a new show title per want.
**Because:**
- An id outlasts translated and changed names. Without one, only the year tells remakes apart, so a film want without a year reuses nothing until a match gives it.
- Reusing keeps the adopted files and parts, so the want is fulfilled by what the library holds. A new show title would download every episode again into the same folders.
- Sonarr's default folder name has no year. TheTVDB adds the year to a name it shares with an older show, and the folder parses without it.

**Revisit if:** remade shows whose folders carry no year get merged.

### One want per title
**Chose:** a `UNIQUE` `want.title_id`. `title_create` for a title with a want widens its scope to the union of the old and the asked, and changes the title's profile. That reopens a done or canceled want. Widening only moves parts out of `skipped`. A match applies the want's scope to every part the title already has. A match onto a title that already has a want is refused.
**Over:** several wants whose scopes add up per part.
**Because:** part state, scope included, is per title ([below](#scope-is-stored-as-part-states)). Adding up scopes would need to know when each part was announced to each want. A want not yet matched, with no ids or a misspelled name, shows to be the same only at the match, so the match refuses there and the reason waits for an answer.
**Revisit if:** people want two profiles for one film or show.

### New episodes join the one want
**Chose:** `future` is stored on the want. A want whose scope may still grow (`Scope::closed`) stays while everything is held, and a refresh adds the new parts to it. A title with no want takes no new part.
- A done want stays, and so does a canceled one. A canceled one's scope is empty (`Scope::nothing`), its held parts stay `available` and the rest go `skipped`.
- The profile stays on the title. Jobs keep `title_id` and a nullable `want_id` with no foreign key, as history.

**Over:** `follow` on the title, with a new want for each batch of new episodes.
**Because:** one show has one want for life, so its scope keeps what was asked, past seasons included, and its id stays.

## What a scope says

### Scope is stored as part states
**Chose:** parts outside a want's scope are `skipped` in `part.state`. `Announced` only matters when a part is added or the scope changes, so it is never stored. Re-scoping works out the real state of a part leaving `skipped`: a media file, else its release dates.
**Over:** keeping the real state and filtering by scope wherever parts are read.
**Because:** every reader (want state, search, upgrades) already ignores `skipped`. A filter has to be remembered in each.
**Revisit if:** two wants need to share one title.

### A selection names whole seasons
**Chose:** a selection is every part, or season numbers (and `seasonless`). An ask naming single episodes is refused (BEHAVIORS.md 1.3). Older wants that name episodes are rewritten to whole seasons once at open.
**Over:** single part numbers beside the seasons; rounding up to the whole season; leaving the stored lists to be read forever.
**Because:** people ask for a full season or nothing. Rounding up would download what nobody asked for, and a list read forever keeps the per-episode code. They are season numbers, not ids, since a want can be scoped before any part exists.
**Revisit if:** people need one episode of a season often enough to ask for it.

### Specials are opt-in, by a flag on scope
**Chose:** `Scope::specials` (default off) lets season 0 into `"all"` and `future`. A chosen season 0 counts regardless. An import maps Sonarr's every season monitored, season 0 too, to `"all"` with `specials`, and season 0 unmonitored to plain `"all"`.
**Over:** making `"all"` mean seasons 1 and up with no way back but listing season 0; a selection variant.
**Because:** specials are mostly extras, and trackers rarely carry them, so a whole-show request kept them missing forever.
**Revisit if:** people ask for specials on most shows.

## The end of a want

### Done is read; `done_at` marks it for SQL
**Chose:** a want reads In library from its scope, parts and the title's `status` at read (`WantState::of`). `fulfill` sets `WantRecord.done_at`, logging `title.completed`, and clears it, logging `title.reopened`. SQL reads open wants by it (`open_want!`: no `done_at`, and a scope that is not empty): `title_list_wanted`, the `bowerbird_wants` gauges, retention, `still_wanted` and the match loop. So done ones lag until the next `fulfill`. A part the source dropped is a flag on the part (`dropped`), set and cleared by each refresh.
**Over:** a stored state; marking a dropped part `skipped`.
**Because:** a stored state goes stale whenever a part, the status or the scope moves. A stale `done_at` only delays an event and a list. `skipped` means outside the scope, and the next `apply_scope` would move it back.
**Revisit if:** something must act the moment a want becomes done, outside the callers of `fulfill`.

### "Still wanted?" is a warning, not a state
**Chose:** after `schedules.ask_if_still_wanted_after` (default `180d`, counted in whole days) with nothing found for parts that are out, the worker raises one `still_wanted` warning per want. Searching continues. `keep` restarts the clock from the answer, `cancel` cancels. A warning is its own table and events, answered and then deleted. It names a title, maybe a want, and parts; a `scan_refused` names a media path instead ([library.md](library.md)).
**Over:** a `stuck` want state; a flag on the want.
**Because:** a warning only asks. It has to stay after the want is looked at, and be reusable: a scan raises one for files that disappeared.
**Revisit if:** warnings pile up unanswered and need expiry.

### Removing a title deletes its files by default
**Chose:** `title_delete` marks the title `removed_at`, cancels its want, hides it and stops scans adopting it again. Its media files are deleted unless `storage.delete_files_of_removed_titles` is off (default on). Shadow refuses a removal that deletes. `title_create` for the title clears the mark.
**Over:** deleting the rows; keeping files by default and asking per removal.
**Because:** deleting rows would let the next scan adopt the files again. People who remove a title expect the space back, and one setting beats a question on every removal. The guard still refuses files it cannot prove are the title's.
**Revisit if:** a removal deletes a file someone wanted.

### Keep and the marks for cleanup are not in the title's body
**Chose:** a table of their own, `cleanup` ([automations.md](automations.md#marks-are-rows-of-their-own-one-for-a-title-and-one-for-each-season)).
**Because:** a refresh writes the body whole, and a season has no body.

### "Locked" is a flag beside the profile
**Chose:** `title.locked`: no upgrades, as BEHAVIORS.md 2.10 defines it. `title_set_profile` sets the profile and `title_update` Locked, each leaving the other, so the title page shows two controls. `title.locked_chosen` marks one a person set, which an import then leaves alone. `title_create` keeps it, because an ask names parts and a profile, not whether held files may be replaced.
**Over:** a `profile_decided` flag that also marks a chosen profile; a reserved profile id meaning none.
**Because:** a profile says what to download, Locked says not to upgrade what is held, and a person needs both. A reserved id would leak into every place that compiles or lists profiles.
**Revisit if:** something must tell a profile a person chose from one a scan gave.

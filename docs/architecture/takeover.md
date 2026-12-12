# Takeover

### The Library decides what is missing, not the source
**Chose:** a monitored film or episode is missing when Bowerbird's Library has no `available` Part for it, whatever Radarr's or Sonarr's `hasFile` says.
**Over:** trusting the source's `hasFile`.
**Because:** the Library is what Bowerbird upgrades and places into. A file the source knows and Bowerbird's scan has not adopted would otherwise get a Profile on a Title with nothing in it and never be fetched. A file adopted later fulfils the Want, so the cost is at most a Want that settles itself.
**Revisit if:** the scan and the source disagree often enough that a run asks for many files already on disk.

### Ids at the boundary, the metadata source at match
**Chose:** an item without a TMDB, TVDB or IMDb id is skipped. One with ids finds its Title as `want_add` does: by a shared id, or by name and year when that Title has no id to compare, as one a scan adopted before a match. An item it does not find becomes a Want carrying the source's ids, and the worker's match resolves them through the metadata source, at its own pace.
**Over:** looking each show up in TMDB during the run, or matching by ids alone.
**Because:** a library of hundreds of shows would make the run take minutes of TMDB calls, and the worker already turns a TVDB id into a TMDB match, paced. A name alone can belong to two shows. Ids alone miss what a scan adopted: the plan would want a film already on disk, while the apply, asking as `want_add` does, attaches to it anyway or brings back a removed Title.
**Revisit if:** a run needs to show TMDB's name or poster before applying.

### One Event per run
**Chose:** a Takeover writes through `want::ask_in` and `want::set_title_in`, which log nothing, and appends one `takeover_applied` with counts and the Title and Want ids it changed.
**Over:** `want_added`, `want_changed` and `title_changed` per item.
**Because:** a first run over a whole Radarr and Sonarr would flood the event log, every Sink and the Live stream with hundreds of Events saying one thing. The ids keep open pages current. A `want_fulfilled` a changed Want triggers is still logged: the log is where a fulfilled Want is kept.
**Revisit if:** a Sink needs to act on each new Want.

### Unmonitored means never upgrade
**Chose:** an unmonitored item whose Title is in the Library, with no open Want, is set to `never_upgrade` (action `never_upgrade`); one not in the Library is left alone, and every unmonitored item reports `missing: 0`.
**Over:** leaving such Titles without a Profile.
**Because:** with `library.adopted_profile` set, the next scan would start upgrading what the person had frozen in Radarr or Sonarr. An open Want here is a newer choice than the source's, so it wins. A Profile alone does not: it may be the Adopted Profile this rule exists to undo, so a re-run drops one set by `title_set` too.
**Revisit if:** people want an unmonitored item to map to a Profile after all.

### A removed Title stays removed
**Chose:** an item whose Title a person removed is listed and skipped.
**Over:** bringing it back, as `want_add` does.
**Because:** the source still monitors it only because Bowerbird never writes back; removing it was the person's choice here.
**Revisit if:** people expect a Takeover to undo removals.

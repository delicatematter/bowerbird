# Takeover

### Radarr and Sonarr are paced as services on the person's own network
**Chose:** `takeover.rate_limit` defaults to 30 calls a second after a burst of 30, and a Takeover source skips `http.per_host_interval_ms`. Episode lists go four at a time.
**Over:** 120 a minute and the half-second per-host interval Indexers and TMDB get.
**Because:** Sonarr answers one show's episodes per call, so a library of 150 shows took a minute at the old pace, past what an agent waits for. INVARIANTS.md 15's polite client is about Indexers: Radarr and Sonarr are the person's own, each call a local database read. At these defaults the rehearsal's plan reads 130 shows in 3.6 s ([rehearsal.md](../rehearsal.md)).
**Revisit if:** a Sonarr on a small machine slows down or answers 429 under a Takeover.

### A plan's reads are kept for the apply after it
**Chose:** each show's episode list is kept for ten minutes in the Memory cache `sonarr_episodes`, beside its series exactly as Sonarr sent it in `/api/v3/series`. A later run (another page, the apply) reads the series list again and reuses a show's episodes only when its series reads byte for byte the same; otherwise it reads them again. `takeover` reports `calls` and `kept`.
**Over:** a plan id the apply passes back; reading everything again; skipping a show's episodes when its season statistics look whole.
**Because:** applying right after planning, or paging through a plan, then costs four calls instead of one per show. A series' season statistics change when a season's or a missing episode's monitoring changes, or a file arrives or goes, forcing a fresh read; they miss only a flip on an episode with a file or an unaired one past the next. They cannot replace the episode lists: once a season has files they cannot prove it wholly monitored.
**Revisit if:** people change Sonarr between planning and applying and expect the apply to see it.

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

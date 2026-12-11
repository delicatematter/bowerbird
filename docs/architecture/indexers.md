# Indexers

### The Indexer kind lives in `bowerbird-torznab`
**Chose:** `Indexer` (`config/indexers/<id>.yaml`) beside its only protocol, with no `protocol` field.
**Over:** the kind in core with a `protocol` tag from the start.
**Because:** Torznab is the only protocol until phase 5, and the kind's fields (URL, key, category map) are Torznab's.
**Revisit if:** a second Indexer protocol lands (Newznab, a Script): move the kind to core and add `protocol`, defaulting to `torznab` so existing files still load.

### Ids replace the name
**Chose:** when the search mode takes `imdbid` or `tmdbid` and the query has one, send only the ids; else the name, with the year appended for a Film.
**Over:** name and ids together.
**Because:** a tracker that ANDs them misses a Release whose name is spelled differently, which is the case ids are for.
**Revisit if:** Indexers with bad ids on their items make id searches miss what a name search finds.

### Standard categories out, remap on the way in
**Chose:** search with Newznab's standard categories for the Kind, dropping any the Indexer's caps do not list; `categories` in the Indexer maps the numbers on returned items only.
**Over:** a per-Indexer list of categories to search.
**Because:** Prowlarr and Jackett translate standard categories to each tracker's own; what leaks back is tracker-specific numbers on results, such as `100001`.
**Revisit if:** a tracker spoken to directly needs its own categories in the query.

### Fixtures are written, not copied
**Chose:** hand-written XML in the shape Prowlarr and Jackett emit, provenance in `crates/bowerbird-torznab/fixtures/README.md`.
**Over:** their recorded test files verbatim.
**Because:** their recordings carry real trackers' names and passkeys. Their test data is GPL (#1, unknown 3), as in parser.md.
**Revisit if:** a bug shows only in a real response: record one, scrub the key, and add it.

### Anime searches by absolute number in the name
**Chose:** an anime Part with an absolute number is searched as `q="Name 03"`, without `season`, `ep` or ids.
**Over:** `season`/`ep`, as for other shows; one request each way.
**Because:** anime releases are named `Name - 03`, so Indexers matching on names find nothing by season and episode. The ids are dropped as whenever the name says the Part. Sonarr asks the same way.
**Revisit if:** an Indexer maps anime season and episode numbers well enough to find more that way.

### Rate limits live in memory, in the HTTP client
**Chose:** a token bucket per Indexer and for TMDB in the shared `HttpClient`, in memory.
**Over:** limits stored in the Store; a limiter inside `Torznab`.
**Because:** a restart forgets at most one burst, which no tracker bans for. `Torznab` is rebuilt on every Config apply and `indexer_test` builds its own, and the grab's `.torrent` fetch in the qBittorrent crate hits the Indexer too: only the shared client sees all of them. The cap stops a far-future Retry-After from silencing an Indexer for days; one call an hour is still polite. Engine searches run inline in the tick, so a queued search delays the tick rather than piling up.
**Revisit if:** several Bowerbird processes share one Indexer account, or a tracker counts a daily quota that a restart would reset.

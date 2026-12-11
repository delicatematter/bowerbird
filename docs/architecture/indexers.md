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

### A Feed is a search with no query, paged back to a Cursor
**Chose:** `t=search` with every Kind's standard categories and no `q`, newest first, one page per request. A poll stops at the Cursor or at a Release published before it, at an empty page, or after `indexers.feed_max_pages`; a first poll reads one page. Not reaching the Cursor opens a Gap.
**Over:** the RSS endpoint Prowlarr also serves; reading a fixed number of pages each poll.
**Because:** Prowlarr and Jackett answer an empty search with the newest Releases in the same Torznab shape a search returns, so one parser serves both. Stopping at the Cursor makes a quiet poll one request. The publish date also stops a poll whose Cursor the Indexer has since deleted, which would otherwise read every page and open a false Gap. Polls run in a loop of their own, so one waiting on the Rate limit never holds up Jobs.
**Revisit if:** an Indexer's empty search is not newest first, or omits Releases its RSS has.

### Seen Release ids are forgotten after `indexers.seen_days`
**Chose:** a table of every Release id a Feed showed, pruned at each poll to the last 90 days.
**Over:** keeping them forever; judging only what is newer than the Cursor.
**Because:** a busy Indexer shows thousands a day, and a Release older than a Cursor never comes back through a Feed. Pages after a Gap overlap what an earlier poll read, which the table filters.
**Revisit if:** Feeds resurface old Releases under their old names.

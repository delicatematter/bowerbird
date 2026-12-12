# Indexers

### The Indexer kind stays in `bowerbird-torznab`, with a `protocol` tag
**Chose:** `protocol: torznab | script` on the existing kind, defaulting to `torznab`; building per protocol, `indexer_test` and the script protocol live in `bowerbird-indexers`, which depends on `bowerbird-torznab`.
**Over:** moving the kind to core, as this entry used to plan.
**Because:** its fields hold a `Secret` and a `RateLimit`, which core cannot name without depending on settings and the HTTP client. Every existing file loads unchanged.
**Revisit if:** a third protocol arrives, or the Torznab-only fields (`api_key`, `categories`) start to confuse script Indexers.

### Indexer scripts convert, Bowerbird fetches ([#327](https://github.com/delicatematter/bowerbird/issues/327))
**Chose:** a script is pure functions: `feed_request(feed)` and `search_request(query)` describe a Site request, `parse(response)` returns a Listing page. Its header is data (`hosts`, `access`, `search`, `feed`, `categories`), checked when the Config item is written.
**Over:** a script that fetches through a host function; a declarative Cardigann-like format.
**Because:** a script that never sends cannot break the Rate limit, loop over a site or see a Secret, and it tests exactly from recordings. A blocking fetch inside a script would also escape the wall-time check (script.md). Pages per poll are `indexers.feed_max_pages`, per search the Indexer's `max_pages`: the script only says whether there is a `next`.
**Revisit if:** a site needs a conversation the request/parse pair cannot describe (form login is planned as `login(step)`).

### Every Site request: hosts only, no redirect, markers filled on the wire
**Chose:** the URL's host must be in the header's `hosts` or the Indexer's `url`; the request goes out unfollowed (a 3xx reaches `parse`), under the Indexer's Rate limit; markers are filled as it leaves and every Access value, plain or percent-encoded, is marked again in the status line, headers and body before `parse` sees them. A body over `script.max_string_size` (4 MiB, not #327's 8) fails the request. A Release link with no `link_request` is fetched as any Indexer's link, redirects followed by hand (below).
**Over:** the shared client's redirect following; trusting the script with values.
**Because:** a redirect could take the filled request to any host. Marking the answer means a passkey the site echoes into its links is stored as a marker. A larger body would fail as script input anyway, with a worse message. A followed link redirect gets markers filled on the first hop only and headers only on its origin.
**Revisit if:** a site transforms a secret before echoing it (JSON-escaped, base64); markers cannot see that.

### Release id rule C
**Chose:** `ReleaseId::with_site_id` hashes the Indexer, the name and, when the Listing has one, its `site_id`; without one the bytes hashed are exactly `ReleaseId::of`'s.
**Over:** `(indexer, name)` alone, which takes a same-name re-upload as seen; `(indexer, site_id)`, where a renamed torrent keeps the old judgment and a reused id hides a new one for `seen_days`.
**Because:** every distinct torrent gets its own id, and every Torznab id already in `release_seen`, Jobs and Refusals stays (pinned per fixture in `response.rs`).
**Revisit if:** a site changes its ids for the same torrent.

### A Listing that breaks the contract is dropped; a page mostly dropped fails
**Chose:** each Listing is checked field by field and dropped with a reason (counted in `feed_list`, `indexer_test` and `bowerbird_indexer_listings_dropped_total`); a misspelt field, a script error or more than half the Listings dropped fails the whole page, so nothing from it is judged. A Feed page not newest first, within or across pages, fails the poll.
**Over:** passing what parses; sorting a Feed quietly.
**Because:** `Read::page` stops at the first older Release, so an unsorted page would end polls early in silence, and a script out of step with its site should be loud, not thin.
**Revisit if:** a site legitimately mixes good rows with many it cannot describe.

### Torznab meets the contract at paging only
**Chose:** `Torznab::feed_page` maps its page number onto the Page token; its items still become Releases in Rust, not through `Listing`.
**Over:** mapping Torznab items onto `Listing` now, as #360 asked.
**Because:** `Listing` has one `category` where Torznab gives several Newznab numbers, requires `published_at` on Feed pages where Torznab keeps undated items, and checks links against `hosts`; any of these would change Torznab's Releases. The `torznab` script (#327 step 5) is where Torznab meets the whole contract.
**Revisit if:** the `torznab` script replaces the Rust parser.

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
**Because:** a restart forgets at most one burst, which no tracker bans for. `Torznab` is rebuilt on every Config apply and `indexer_test` builds its own: only the shared client sees all of them. The cap stops a far-future Retry-After from silencing an Indexer for days; one call an hour is still polite. Engine searches run inline in the tick, so a queued search delays the tick rather than piling up.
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

### A link turned down with 401 or 403 is the Indexer failing
**Chose:** `forbidden` from the Indexer's link fetch; the Job waits, the Indexer's `link_error` shows as the Feed's `link_error`, one `indexer_failing` Event per reason, and Jobs from it try again ten minutes later. A grab from it clears it.
**Over:** refusing the Release, as every other 4xx does; storing it in the Feed's own `error`.
**Because:** a wrong or expired key would refuse every Release from that Indexer in turn until Parts need help, and fixing the key would not bring them back. A Feed can still work with links turned down, so a good poll must not clear the link failure, nor the failure send the Indexer to daily searches.
**Revisit if:** an Indexer answers 403 for one Release it withholds, not for a bad key.

### Links at rest hold Secret markers, found by value
**Chose:** as a Release is parsed, each of the Indexer's secret values in its link or info URL, plain or percent-encoded once or twice, becomes a marker (`⟦access:api_key⟧`). `Access::fill` puts it back only inside the Indexer's fetch. Errors and logs about an Indexer go through `bowerbird_http::redact`: its values first, then parameter names as a second net.
**Over:** redacting by parameter name; keeping the raw link and hiding it per call site.
**Because:** a passkey can sit in a path, a `;tp=` parameter or a magnet's `tr=`, where no name gives it away, and a marker is reversible where `REDACTED` is not. With `DownloadLink` holding only the marked form, a new place that stores or shows a link cannot leak. A marker for a value the Config no longer gives is `forbidden`, so its Jobs wait for the key, not refuse.
**Revisit if:** a site transforms the key (hashes it) before putting it in links; markers cannot see that.

### The Indexer fetches its own link
**Chose:** `IndexerProtocol::fetch_link` gives the Download client a torrent file or a magnet; the HTTP client follows redirects by hand, every hop under the Indexer's Rate limit, the Indexer's headers only to the link's own origin, and no `Referer` anywhere. A Release whose Indexer left Config is refused.
**Over:** the Download client GETting the link itself; reqwest's own redirects.
**Because:** a site that wants its cookie or a header on the download only works this way, and the secrets stay with the Indexer. reqwest keeps custom headers across hosts and sends the previous address, key and all, as `Referer`. Without its Indexer a marked link cannot be filled, and a Job waiting for a removed Indexer would wait for good.
**Revisit if:** removing and re-adding an Indexer while its Jobs are mid-grab turns out common.

# Indexers

### The Indexer kind stays in `bowerbird-torznab`, with a `protocol` tag
**Chose:** `protocol: torznab | script` on the existing kind, defaulting to `torznab`; building per protocol, `indexer_test` and the script protocol live in `bowerbird-indexers`, which depends on `bowerbird-torznab`.
**Over:** moving the kind to core, as this entry used to plan; splitting `indexer` into one kind per protocol.
**Because:** its fields hold a `Secret` and a `RateLimit`, which core cannot name without depending on settings and the HTTP client. Every existing file loads unchanged. The Torznab-only fields are hidden per protocol on Settings > Indexers and refused on a script Indexer, which is cheaper than a second kind.
**Revisit if:** a third protocol arrives.

### Indexer scripts convert, Bowerbird fetches ([#327](https://github.com/delicatematter/bowerbird/issues/327))
**Chose:** a script is pure functions: `feed_request(feed)` and `search_request(query)` describe a Site request, `parse(response)` returns a Listing page. Its header is data (`hosts`, `access`, `search`, `feed`, `categories`), checked when the Config item is written.
**Over:** a script that fetches through a host function; a declarative Cardigann-like format.
**Because:** a script that never sends cannot break the Rate limit, loop over a site or see a Secret, and it tests exactly from recordings. A blocking fetch inside a script would also escape the wall-time check (script.md). Pages per poll are `indexers.feed_max_pages`, per search the Indexer's `max_pages`: the script only says whether there is a `next`.
**Revisit if:** a site needs a conversation the request/parse pair cannot describe. A form sign-in is one such conversation, and `login` describes it a request at a time (below).

### Every Site request: hosts only, no redirect, markers filled on the wire
**Chose:** the URL's host must be in the header's `hosts` or the Indexer's `url`; the request goes out unfollowed (a 3xx reaches `parse`), under the Indexer's Rate limit; markers are filled as it leaves and every Access value, plain or percent-encoded, is marked again in the status line, headers and body before `parse` sees them. A body over the Script host's 4 MiB string limit (`ScriptLimits::max_string_size`, not #327's 8) fails the request. A Release link with no `link_request` is fetched as any Indexer's link, redirects followed by hand (below), each hop on the Hosts or a magnet. Hosts match by exact name, so a script lists a tracker's download subdomain too.
**Over:** the shared client's redirect following; trusting the script with values.
**Because:** a redirect could take the filled request, or a link's filled first hop, to any host. Marking the answer means a passkey the site echoes into its links is stored as a marker. A larger body would fail as script input anyway, with a worse message. A followed link redirect gets markers filled on the first hop only and headers only on its origin.
**Revisit if:** a site transforms a secret in a way the marker transforms (below) do not cover.

### Signing in: a pasted cookie, or a form `login` describes ([#407](https://github.com/delicatematter/bowerbird/issues/407))
**Chose:** a header's `sign_in` lists, in order, the ways its site knows who is asking; none listed means the keys in `access` do. An Indexer uses the first whose Access it gives, and falls to the next when a form sign-in is answered with a `challenge`. Bowerbird sends every sign-in request and holds every cookie; the script sees markers only.

| `sign_in` | The script declares | Bowerbird does | When it fails, a person |
|---|---|---|---|
| (none) | keys it uses, as `access` names | fills markers on the wire | fixes the key in the Indexer's `access` |
| `cookie` | nothing more; the Indexer gives `access.cookie`, the whole Cookie header from a browser | sends it on every Site request and link; each value of 8+ characters is marked too; `signed_out` is failing, "the cookie is no longer accepted" | signs in with a browser and pastes the new cookie |
| `form` | `login(sign_in)`, typically: GET the form for its token, POST `access("username")` and `access("password")`, `()` on the redirect | runs `login` when it has no Site session, each request under the Rate limit and to the Hosts only; keeps the cookies set, each marked `⟦access:session.<cookie>⟧` and filled again only on its own Site requests (a form token the site also set as a cookie, Tracker Two's `fk`); on `signed_out` from `parse`, signs in again once and resends; `signed_out` from `login` (a wrong password) or a `challenge` is failing and held until the Indexer's `access` changes; at most `SIGN_INS_PER_DAY` (3) a UTC day, not counting one the site never answered (down, a 5xx, a `site_said`); a grab's link fetch does not sign in again after the site ended the session, so it fails until the next poll | fixes the password, or turns off the second factor or CAPTCHA for the account, or switches the Indexer to a pasted cookie |

**Over:** a cookie jar per HTTP client; letting `login` read the cookies; trying a refused sign-in again on the next poll.
**Because:** a jar reqwest keeps would follow the client, not the Indexer, and send one site's session to another site sharing a host. A script that saw the cookie could leak it into a Listing; a session marker it sends back is filled only toward the Hosts. Sites lock accounts after a few failed sign-ins, so a wrong password is tried once; a second factor or a CAPTCHA needs a person by design, so Bowerbird never tries one. The day's cap stops a site that ends every session from turning each poll into a sign-in. The sign-in requests count against the daily quota like any other.
**Revisit if:** a site sets its session through script on the page rather than Set-Cookie, or needs a sign-in field `login` cannot see (a JavaScript-computed token).

### Link Access: a site's own secrets, taken from its answers ([#477](https://github.com/delicatematter/bowerbird/issues/477))
**Chose:** a header's `link_access` names values the site puts in its links as `name=value`; `send` takes them from every raw Site response (URL, headers and body) before marking it with them and the Access. Kept per Indexer in memory alone, cleared when the Config's Access changes. A link needing one not seen since start fails `unavailable`, so its Job waits for the next poll or search to bring it.
**Over:** asking the operator for them (three Secrets for Tracker One, #486); letting `parse` hand them over; storing them.
**Because:** the site already sends them in every torrent's link, as Sonarr relies on, so a person giving them adds a step and a way to get them wrong. Taking them before `parse` keeps the rule that a script sees markers only. Memory alone, as for a Site session: a stored copy protects nothing a stored key does not. A restart costs grabs until the first poll; `unavailable` rather than `forbidden` keeps that from raising `link_refused`.
**Revisit if:** a site's answers carry the value only transformed, or a grab after a restart cannot wait for a poll (a Feed turned off with searches rare).

### A Site session lives in memory alone
**Chose:** the cookies a form sign-in got live in `SiteSessions`, per Indexer, shared by every build of it so a Config apply keeps them; a restart signs in again.
**Over:** storing them encrypted; storing them hashed.
**Because:** a hash cannot be replayed, and the cookie must go back to the site as it came. Encrypted at rest needs a key, and a key beside the database protects nothing the person who can read the database lacks. One sign-in per restart costs two Site requests of the day's quota.
**Revisit if:** restarts become frequent enough that the sign-ins they cost matter to a site's limits, or a site emails the account on every new sign-in.

### HTML pages read by a selector subset ([#407](https://github.com/delicatematter/bowerbird/issues/407))
**Chose:** `response.html()` and `parse_html(text)` give a read-only tree; `select`, `first`, `text` and `attr` take tags, `*`, `.class`, `#id`, `[attr]`, `[attr=v]` (and `~=`, `^=`, `$=`, `*=`), joined by a space or `>`, listed by `,`. Parsed by html5ever (MIT or Apache-2.0) into `markup5ever_rcdom` and copied at once into a tree that can cross threads. A page nested deeper than 2000 by its tags is refused before parsing; elements deeper than 256 are left out; a selector is at most 256 characters. This lifts #327's deferral of HTML host functions.
**Over:** `scraper` (its `selectors` and `cssparser` are MPL-2.0, which deny.toml allows only per crate); regexes over the page; a full CSS engine.
**Because:** private trackers that sign in with a form mostly list in HTML pages with no API, so a form sign-in is no use without them. html5ever parses as browsers do, so the sloppy HTML of such sites reads the same as in a browser. Pure Rust, no libc. Its tree builder takes time growing with the square of the nesting, and the 4 MiB body cap does not bound that; the pre-check does.
**Revisit if:** a script needs a pseudo-class (`:nth-child`) or a sibling combinator; or rcdom, an unsupported test DOM, stops tracking html5ever's releases.

### A key echoed transformed is marked by every transform Bowerbird knows ([#385](https://github.com/delicatematter/bowerbird/issues/385))
**Chose:** marking looks for each Access value of 8 or more characters as it is, base64, base64url, hex, SHA-1 and SHA-256 (lowercase hex), each plain or percent-encoded. It looks for all of them, always, for every Indexer. The marker names the transform (`⟦access:passkey:sha1⟧`), so filling applies it again.
**Over:** a script header that names the transforms its site uses; refusing to show bodies for such an Indexer.
**Because:** a header is one more thing a script author must know to declare, and when it is missing the key leaks, so it is not safe by default. Refusing bodies takes `indexer_response` away from the Indexers that need repair the most. Looking for a few fixed forms costs little and needs nobody to declare anything. A hash cannot be reversed, but filling only needs the value. Short values would match unrelated text in hex or base64.
**Revisit if:** a site echoes a key under a transform not in the list (a keyed HMAC, a salt, uppercase hex, unpadded standard base64). Markers cannot see that. The fixtures check (a token that looks like a key) is the remaining net.

### Built-in scripts are named for their site ([#434](https://github.com/delicatematter/bowerbird/issues/434))
**Chose:** three built-in scripts, `tracker_one`, `tracker_two` and `tracker_three`, each with its site's `name`, `url`, `hosts` and, where a source states one, a `rate_limit`. Each header cites its public source, and every field, path and category comes from there; a `rate_limit` stricter than the source's names why in the script (tracker_one: #468). `tests/script_protocol.rs` configures its own scripts against a site of its own to test the protocol.
**Over:** scripts per wire shape named for no site; example scripts for made-up shapes.
**Because:** the project chose to name the trackers. A script per site can hold its host, categories and limit, so adding one is picking it in Settings and giving its Secret files. A shape script proved nothing about any site.

| Script | Sign-in | Rate limit | Proven |
|---|---|---|---|
| `tracker_one` | none: `api_key` in the JSON-RPC params; `authkey`, `torrent_pass` are Link Access | 1 per 10 s, 100 a day (hourly cap: #468) | recorded searches (#477) |
| `tracker_two` | `[form, cookie]` | the settings' | sign-in form recorded; sign-in and search unproven (#469) |
| `tracker_three` | `[form]` | the settings' | recorded sign-in, Feed and searches (#470); fetching a Release: #472 |

**Revisit if:** a source changes under a script (the cited commit is where to diff from).

### Fixtures are Site responses with the Listings they yield
**Chose:** `scripts/<id>/fixtures/<case>.json` holds a Site response as `indexer_response` gives it and the Listings, `next` and drops (or typed failure) `parse` must yield; `tests/fixtures.rs` fails on a script with none, a different yield, or a token that looks like a key (16+ letters and digits, not a 40-digit info hash). How to add one: [`tests/fixtures.rs`](../../crates/bowerbird-indexers/tests/fixtures.rs).
**Over:** raw bodies beside hand-written expectations; checking keys by name.
**Because:** the answer is already marked by Bowerbird, so a fixture taken from `indexer_response` holds markers, never values; an expectation the script writes and a person reads is quicker than one typed by hand. A key can sit where no name gives it away (a path, a magnet's `tr=`), so the check goes by its look.
**Revisit if:** a real site's ids look like keys; allow them by field, not by loosening the look.

### Fixtures from a real tracker: recorded once, scrubbed, or written by hand
**Chose:** a fixture is either taken from `indexer_response` after one call a person chose, under the script's Rate limit, then scrubbed of every account value and labelled recorded with its date; or written by hand from the header's source and said so in the folder's README. `tests/fixtures.rs` holds every fixture's hosts to the script's `url` and `hosts`. Tests never call a real site.
**Over:** recording fixtures in CI or in tests.
**Because:** a tracker bans an account, not a test run, so every real call is one a person chose.
**Revisit if:** a site's ids look like keys to the fixtures check.

### The last Site responses live in memory, for repair
**Chose:** each script Indexer keeps its last 4 Site requests and responses, bodies cut at 256 KiB, read by `indexer_response`; `indexer_test` adds, per Listing, the fields read and for a dropped one its reason, field and value. A Listing page serde refuses, or one mostly dropped, fails naming the script, `parse`, the field and the value. `date` and `rfc2822` hand back text they cannot read, so the contract names it. A search Listing with such a date is dropped as `bad_published_at`, not kept undated.
**Over:** storing responses; `date` returning `()`, which drops a Listing as `no_published_at` with no value to show.
**Because:** repair needs the exact bytes `parse` saw, and a stored copy would outlive the reason to keep it. Responses are marked before anything sees them, so the answer holds no secret.
**Revisit if:** repair needs a response from before a restart.

### One rule for when an Indexer is failing, whatever its protocol
**Chose:** the causes below, the same for Torznab and script Indexers. While failing, the Indexer has one `indexer_failing` Warning ("tracker: signed out since …"), reworded if the cause changes; `bowerbird_indexer_failing` is 1. A Torznab 401 or 403, or Newznab error 100 to 199, is `forbidden` in `TorznabError`'s mapping; `HttpError`'s own stays `unavailable` for every other caller.

| Cause | Protocol | Raised by | Jobs wait for links | Cleared by |
|---|---|---|---|---|
| `refused` | both: 401, 403, Newznab 100 to 199; a script's `signed_out` or `challenge`; the day's sign-ins spent | a Feed poll or search failing `forbidden` | yes | a good poll or search, or a grab |
| `changed` | script: `changed` | a Feed poll or search | no | a good poll or search |
| `mostly_dropped` | script: more than `MOSTLY_DROPPED` (half) of a page's Listings dropped | a Feed poll or search | no | a good poll or search |
| `link_refused` | both: 401, 403 on a Release link | a grab | yes | a grab |

**Over:** the Feed's `error` alone; a Warning per failed poll.
**Because:** each cause is a person's job (a key, or the script) and recurs on every call until fixed, so with no grab due nobody would hear of it. A site merely down (5xx, a timeout, 429) fixes itself: the Feed's `error` and `bowerbird_feed_poll_failing` say so, searches fail `unavailable`, no Warning. A poll asks for no link, so it cannot clear `link_refused` (#382). `changed` and `mostly_dropped` ride on `OperationError::indexer_failing` rather than new `ErrorKind`s: to every other surface they are `unavailable`, and only the Engine acts on the cause.
**Revisit if:** a script's Feed fails while its search works, which flips the Warning on each; or a site signs out its Feed while its links still work.

### Release id rule C
**Chose:** `ReleaseId::with_site_id` hashes the Indexer, the name and, when the Listing has one, its `site_id`; without one the bytes hashed are exactly `ReleaseId::of`'s.
**Over:** `(indexer, name)` alone, which takes a same-name re-upload as seen; `(indexer, site_id)`, where a renamed torrent keeps the old judgment and a reused id hides a new one for `seen_days`.
**Because:** every distinct torrent gets its own id, and every Torznab id already in `release_seen`, Jobs and Refusals stays (pinned per fixture in `response.rs`).
**Revisit if:** a site changes its ids for the same torrent.

### A Listing that breaks the contract is dropped; a page mostly dropped fails
**Chose:** each Listing is checked field by field and dropped with a reason (counted in `feed_list`, `indexer_test` and `bowerbird_indexer_listings_dropped_total`); a misspelt field, a script error or more than half the Listings dropped fails the whole page, so nothing from it is judged. A Feed page not newest first fails the poll; each page is checked alone.
**Over:** passing what parses; sorting a Feed quietly; checking across pages, which failed every poll of a busy site paged by number, whose next page repeats the last Listings of this one (#422).
**Because:** `Read::page` stops at the first older Release, so an unsorted page would end polls early in silence, and a script out of step with its site should be loud, not thin. A repeat across pages is harmless: `Read::page` drops it by id.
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

### Rate limits live in the HTTP client; an Indexer's is written ahead to the Store ([#385](https://github.com/delicatematter/bowerbird/issues/385))
**Chose:** a token bucket per service in the shared `HttpClient`. For an Indexer, its next due time, pause and daily count go to `indexer_rate_limit` up to 5 calls ahead (at most its `burst`): the row is written, before the call goes, only once a call passes what is stored. Saves keep the later value of each field. A restart reads the row on the Indexer's next call or `indexer_list`. TMDB, Metadata sources and Import sources stay in memory.
**Over:** in memory alone, as before; a write on every call; a write on shutdown or on a timer.
**Because:** a tracker counts what it was sent, not what Bowerbird remembers. Without the row a restart sends a fresh burst and starts the daily count again. Writing ahead costs one small write per 5 calls. In exchange, a restart can cost up to 5 calls of waiting and of the day's quota, but never grant one. Writing on shutdown or on a timer loses everything in a crash. `Torznab` is rebuilt on every Config apply and `indexer_test` builds its own, so only the shared client sees all of them. The cap stops a far-future Retry-After from silencing an Indexer for days; one call an hour is still polite. Engine searches run inline in the tick, so a queued search delays the tick rather than piling up. If the store fails, calls go on under the limit in memory, and a warning is logged.
**Revisit if:** several Bowerbird processes share one Indexer account (the row is read once per process), or restarts are frequent enough that 5 calls each matter to a small `per_day`.

### A daily quota resets at 00:00 UTC and refuses at once
**Chose:** `rate_limit.per_day` counts an Indexer's calls of every kind (Feed, search, caps, each link hop) from 00:00 UTC on Bowerbird's clock. Once it is spent, a call fails at once: `Indexer x: daily quota of 100 spent, resets in 5h 3m`, which a Feed shows as its `error`. `indexer_list` shows `used`, `left` and `resets_at`.
**Over:** a rolling 24 hours; queueing the call until the reset.
**Because:** a fixed instant needs one count and one day number per Indexer. A rolling window would need a time for every call. A wait of hours would hold a Feed poll or a tick that has other work to do, and the poll and search loops already try again on their own schedule.
**Revisit if:** a tracker counts a rolling day and Bowerbird runs close to its quota. Until then, set `per_day` below the tracker's number by one burst.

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
**Chose:** `forbidden` from the Indexer's link fetch is `link_refused` (table above); the Job waits, the Feed's `failing` shows why, and Jobs from it try again ten minutes later.
**Over:** refusing the Release, as every other 4xx does; storing it in the Feed's own `error`.
**Because:** a wrong or expired key would refuse every Release from that Indexer in turn until Parts need help, and fixing the key would not bring them back. A Feed can still work with links turned down, so the failure must not send the Indexer to daily searches.
**Revisit if:** an Indexer answers 403 for one Release it withholds, not for a bad key.

### Links at rest hold Secret markers, found by value
**Chose:** as a Release is parsed, each of the Indexer's secret values in its link or info URL, plain or percent-encoded once or twice, becomes a marker (`⟦access:api_key⟧`). `Access::fill` puts it back only inside the Indexer's fetch. Errors and logs about an Indexer go through `bowerbird_http::redact`: its values first, then parameter names as a second net.
**Over:** redacting by parameter name; keeping the raw link and hiding it per call site.
**Because:** a passkey can sit in a path, a `;tp=` parameter or a magnet's `tr=`, where no name gives it away, and a marker is reversible where `REDACTED` is not. With `DownloadLink` holding only the marked form, a new place that stores or shows a link cannot leak. A marker for a value the Config no longer gives is `forbidden`, so its Jobs wait for the key, not refuse.
**Revisit if:** a site transforms the key before putting it in links in a way the marker transforms do not cover.

### The Indexer fetches its own link
**Chose:** `IndexerProtocol::fetch_link` gives the Download client a torrent file or a magnet; the HTTP client follows redirects by hand, every hop under the Indexer's Rate limit, the Indexer's headers only to the link's own origin, and no `Referer` anywhere. A Release whose Indexer left Config is refused.
**Over:** the Download client GETting the link itself; reqwest's own redirects.
**Because:** a site that wants its cookie or a header on the download only works this way, and the secrets stay with the Indexer. reqwest keeps custom headers across hosts and sends the previous address, key and all, as `Referer`. Without its Indexer a marked link cannot be filled, and a Job waiting for a removed Indexer would wait for good.
**Revisit if:** removing and re-adding an Indexer while its Jobs are mid-grab turns out common.

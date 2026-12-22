# Indexers

### A Tracker is read through an Adapter, and nothing else ([#532](https://github.com/delicatematter/bowerbird/issues/532))
**Chose:** the `tracker` kind lives in `bowerbird-indexers` and names its `adapter`; there is no protocol choice. A file still carrying `protocol`, `api_key` or `categories` is refused as an unknown field.
**Over:** keeping Torznab beside Adapters for Prowlarr and Jackett; the kind in core.
**Because:** Torznab is itself an Adapter, and an agent adds an Adapter for any other site (#917). A second protocol costs a crate, fields hidden per protocol in Settings, and checks that each protocol's fields stay off the other. Core cannot name a `Secret` or a `RateLimit` without depending on settings and the HTTP client.
**Revisit if:** a site's answers cannot be described by an Adapter.

### Adapters convert, Bowerbird fetches ([#327](https://github.com/delicatematter/bowerbird/issues/327))
**Chose:** an Adapter is pure functions: `feed_request(feed)` and `search_request(query)` describe a Site request, `parse(response)` returns a Listing page. Its header is data (`hosts`, `access`, `search`, `categories`), checked when the Config item is written.
**Over:** an Adapter that fetches through a host function; a declarative Cardigann-like format.
**Because:** an Adapter that never sends cannot break the Rate limit, loop over a site or see a Secret, and it tests exactly from recordings. A blocking fetch inside an Adapter would also escape the wall-time check (script.md). Pages per poll are at most 10, per search the Tracker's `pages_per_search`: the Adapter only says whether there is a `next`.
**Revisit if:** a site needs a conversation the request/parse pair cannot describe. A form sign-in is one such conversation, and `login` describes it a request at a time (below).

### The Adapter contract is served from the tables the host runs on ([#920](https://github.com/delicatematter/bowerbird/issues/920))
**Chose:** `adapter_contract` builds its answer from the tables and types the host runs on; a test fails when a registered host function is missing from it. An Adapter's YAML comes only by name, so every answer stays under 48 KiB, which a test holds for each Adapter in both forms. Measured: 38.2 KB with none, 45.4 KB for `tracker_three`, 46.9 KB at most (`tracker_two`).
**Over:** a hand-written contract in docs; every built-in's YAML in each answer.
**Because:** agents add their own Adapters (#917), and a second copy of the contract drifts from what the host does.
**Revisit if:** the built-in Adapters get small enough to ship whole.

### The Adapter contract only grows ([#921](https://github.com/delicatematter/bowerbird/issues/921))
**Chose:** `crates/bowerbird-indexers/contract.json` holds the functions (when required, input and output schemas), host function and failure signatures, and the header schema. `the_contract_only_grows` fails on anything removed or retyped, and on any addition until the file is rewritten. Doc text, type names and `limits` are left out.
**Over:** versioning the contract; snapshotting the whole answer.
**Because:** Adapters live in the operator's Config, not here, and `Listing` and the header refuse unknown fields, so a removal breaks a saved Adapter only when it next runs. Doc text and type names break no Adapter. Limits are numbers the host tunes and serves live. A lowered limit fails an Adapter loudly, as a limit hit, not silently.
**Revisit if:** a contract change must break Adapters. Then Bowerbird has to tell the operator which saved Adapters it breaks.

### Agents add Adapters ([#917](https://github.com/delicatematter/bowerbird/issues/917))
**Chose:** an agent adds an Adapter for any site through operations alone: it reads `adapter_contract`, checks with `adapter_check` on recorded answers, tests with `indexer_test` live for one page, and saves an `adapter` Config item. It runs on the same host and under the same limits as a built-in. [`docs/adapters.md`](../adapters.md) walks it with a made-up site, and a test runs every block on that page.
**Over:** built-in Adapters only, so each new site waits for a new Bowerbird; a store or folder of its own for added Adapters; a version field.
**Because:** a product decision. Config already has one write path that logs its Caller, and the contract only grows, so there is no version to check. The guide's site is made up, as #434 ruled out for shipped Adapters: it proves nothing about a real site, only that the page matches the operations.
**Revisit if:** a site needs what the contract lacks (a host function, a sign-in `login` cannot describe). Add it; the contract only grows.

### Every Site request: hosts only, no redirect, markers filled on the wire
**Chose:** the URL's host must be in the header's `hosts` or the Tracker's `url`; the request goes out unfollowed (a 3xx reaches `parse`), under the Tracker's Rate limit; markers are filled as it leaves and every Access value, plain or percent-encoded, is marked again in the status line, headers and body before `parse` sees them. A body over the Script host's 4 MiB string limit (`ScriptLimits::max_string_size`) fails the request. A Release link is fetched as any Tracker's link, redirects followed by hand (below), each hop on the Hosts or a magnet. A magnet Listing is dropped `bad_link` unless every marker in it sits in a `tr=` tracker on the Hosts: nothing fetches a magnet, but its markers are filled before the Download client announces to whatever it names. Hosts match by exact name, so an Adapter lists a tracker's download subdomain too. A host is reached over https on its usual port; plain http or another port only as the Tracker's `url` has it, so a link never sends a key in clear for a site on https. The address a host resolves to is not checked: a Tracker may sit at home or behind a proxy that resolves for it, and over https a name pointed at an inside machine fails the certificate check. A Tracker on plain http has no such check. A link or name is capped and holds no control character: qBittorrent reads each line of `urls` as a download.
**Over:** the shared client's redirect following; trusting the Adapter with values.
**Because:** a redirect could take the filled request, or a link's filled first hop, to any host. Marking the answer means a passkey the site echoes into its links is stored as a marker. A larger body would fail as script input anyway, with a worse message. A followed link redirect gets markers filled on the first hop only and headers only on its origin.
**Revisit if:** a site echoes a secret neither plain nor percent-encoded (below).

### Signing in: the form `login` describes, and nothing else ([#407](https://github.com/delicatematter/bowerbird/issues/407), [#1051](https://github.com/delicatematter/bowerbird/issues/1051))
**Chose:** a header's `sign_in: [form]` means the site wants a user name and password; none listed means the keys in `access` do. Bowerbird sends every sign-in request and holds every cookie; the Adapter sees markers only. A header's `session_cookie` names the cookie that proves the sign-in worked: `login`'s `()` signs in only if the site set it. Without it, any cookie will do. A sign-in is spent once a request carrying a value of the Tracker's `site.access` has left and the site answered it with no sign-in: it counts against the day's sign-ins and is held like a refusal, since the site may have counted it ([#599](https://github.com/delicatematter/bowerbird/issues/599)). One that failed before then is given back. So is one whose request got no HTTP answer at all (a connection, TLS, proxy or timeout failure): it holds nothing, fails `unavailable` with no failing cause so the Tracker reads Not answering, and is tried again at the next poll or search, at most `UNANSWERED_SIGN_INS_PER_HOUR` (4) an hour. One cut off after `Indexers::stop` (SIGTERM, or a restart to apply settings) records nothing.

| `sign_in` | The Adapter declares | Bowerbird does | When it fails, a person |
|---|---|---|---|
| (none) | keys it uses, as `access` names | fills markers on the wire | fixes the key on the Tracker's page, as `tracker.api_key` |
| `form` | `login(sign_in)`, typically: GET the form for its token, POST `access("username")` and `access("password")`, `()` on the redirect | runs `login` when it has no Site session, each request under the Rate limit and to the Hosts only; keeps the cookies set, each marked `⟦access:session.<cookie>⟧` and filled again only on its own Site requests (a form token the site also set as a cookie, Tracker Two's `fk`); on `signed_out` from `parse`, signs in again once and resends; `signed_out` from `login` (a wrong password) or a 401 or 403 page, a `challenge`, or no `session_cookie` is failing and held (a Sign-in hold, below); at most `SIGN_INS_PER_DAY` (3) a UTC day besides the first after each start, spent as above; a grab's link fetch does not sign in again after the site ended the session, so it fails until the next poll | fixes the password, or turns off the second factor or CAPTCHA for the account; or, having checked the account in a browser, clears the hold |

**Over:** a cookie jar per HTTP client; letting `login` read the cookies; trying a refused sign-in again on the next poll; a cookie pasted from a browser, used when the form meets a CAPTCHA.
**Because:** a jar reqwest keeps would follow the client, not the Tracker, and send one site's session to another site sharing a host. An Adapter that saw the cookie could leak it into a Listing; a session marker it sends back is filled only toward the Hosts. Sites lock accounts after a few failed sign-ins, so a wrong password is tried once; a second factor or a CAPTCHA needs a person by design, so Bowerbird never tries one. The day's cap stops a site that ends every session from turning each poll into a sign-in. The sign-in requests count against the daily quota like any other. A pasted cookie was a second way in that a person had to renew by hand; the project ruled it out (#1051). `sign_in` stays a list because stored Adapters hold one, and stored items are not reshaped ([rust.md](../conventions/rust.md#stored-records)).
**Revisit if:** a site sets its session through script on the page rather than Set-Cookie, or needs a sign-in field `login` cannot see (a JavaScript-computed token).

### A Sign-in hold is stored and ends only by a person ([#675](https://github.com/delicatematter/bowerbird/issues/675))
**Chose:** a held form sign-in is stored in `indexer_sign_in_hold` with since when, why (`refused` by the site, or `unexpected`: an answer after its credentials left that is no sign-in; `unanswered`, which older builds wrote for no answer at all, is lifted at start) and the error calls fail with, so a restart keeps it. It ends only by `sign_in_hold_clear` ("Clear hold" on the Tracker's page, logged `sign_in_hold_cleared` with its Caller), which signs in nothing itself: the next Feed poll or search signs in once, under the Rate limit. Or by changing the Tracker's Access: the record keeps an Argon2 hash of the Access it was made with, and a session meeting another Access deletes it, even one changed while Bowerbird was stopped, and `tracker_list` settles the session the same way. A record whose hash cannot be read counts as made with another Access. Removing a Tracker leaves its record: one added back with the same id and Access is held again.
**Over:** a hold that expires; one in memory alone; a field on the `indexer_rate_limit` record; a plain SHA-256 of the Access.
**Because:** an expiring or restart-released hold posts a wrong password again on a schedule, which is how sites lock accounts. No answer is no refusal: holding it stopped a Tracker for good over its proxy going down in a deploy, and the hourly cap bounds what an outage posts. The Rate limit record is written through `bowerbird_http`'s merge, which knows nothing of holds, and a Tracker can be held before that row exists. A fast hash of a password is cheap to guess from a copy of the database; Argon2 costs tens of milliseconds, paid when a hold is made and once per held Tracker after a start.
**Revisit if:** an Access needs comparing on every call, where the hash's cost would show.

### Link Access: a site's own secrets, taken from its answers ([#477](https://github.com/delicatematter/bowerbird/issues/477))
**Chose:** a header's `link_access` names values the site puts in its links as `name=value`; `send` takes them from every raw Site response (URL, headers and body) before marking it with them and the Access. Kept per Tracker in memory alone, cleared when the Config's Access changes. A link needing one not seen since start fails `unavailable`, so its Job waits for the next poll or search to bring it.
**Over:** asking the operator for them (three Secrets for Tracker One, #486); letting `parse` hand them over; storing them.
**Because:** the site already sends them in every torrent's link, as Sonarr relies on, so a person giving them adds a step and a way to get them wrong. Taking them before `parse` keeps the rule that an Adapter sees markers only. Memory alone: every poll brings them again, so a stored copy would save little. A restart costs grabs until the first poll; `unavailable` rather than `forbidden` keeps that from raising `link_refused`.
**Revisit if:** a site's answers carry the value only transformed, or a grab after a restart cannot wait for a poll (a Feed turned off with searches rare).

### Tracker Three's download link from the list page's key ([#472](https://github.com/delicatematter/bowerbird/issues/472))
**Chose:** the `tracker_three` Adapter builds `torrents.php?action=download&id=<id>&key=⟦access:key⟧`; `key` is Link Access, read from the download template every list page's script carries.
**Over:** the site's `ajax.php?action=torrent_drop` page, read for the link and then fetched: two Site requests per grab.
**Because:** one Site request per grab instead of two, and no new protocol step.
**Revisit if:** Tracker Three's list pages stop carrying the template; grabs would then fail `unavailable` after a restart, or as a site refusal while a stale key is still held.

### A Site session lives in memory alone ([#2662](https://github.com/delicatematter/bowerbird/issues/2662))
**Chose:** the cookies a form sign-in got live in `SiteSessions`, per Tracker, and nowhere else. After a start the first call that needs the Tracker signs in, under the session's lock, so calls waiting on it share that one sign-in.
**Over:** the cookies sealed in `indexer_site_session` across a restart (#1799).
**Because:** a product decision. The day's cap (below) still bounds what restarts cost a site. A row an older build sealed with cookies is never opened for them; the next count written replaces it.
**Revisit if:** a site locks accounts that sign in once per start.

### The day's sign-ins ride in the DaysSignIns row, stored before the sign-in ([#1801](https://github.com/delicatematter/bowerbird/issues/1801))
**Chose:** `DaysSignIns.sign_ins`, plain beside a sealed empty Jar, in the same row. A count is stored before its sign-in is sent, and one that cannot be stored fails the call.
**Over:** a table of its own; the count inside the seal; warning and signing in anyway.
**Because:** the row already opens only with its Access, so a count made with another password goes with it, as an Access change resets the count in memory. Plain needs no new seal shape. The cap is a promise to the site: a sign-in Bowerbird could forget at a restart is one it must not make.
**Revisit if:** a site counts sign-ins per account across Access changes, so a password change must not reset the count.

### A start's sign-in is outside the day's count ([#2717](https://github.com/delicatematter/bowerbird/issues/2717))
**Chose:** the first sign-in after a start, flagged in memory on the `SiteSession`, counts none of the day's three. Every later one in the run counts, stored as before. Once the three are spent, a start signs in nothing until 00:00 UTC.
**Over:** counting every sign-in (#1801), under which restarts locked Trackers out with sessions the site never ended; storing the count only for sessions the site ended, which needs the cause kept per sign-in.
**Because:** the cap guards against a site that ends every session, and a start's sign-in is the one 3.17 makes for any Tracker. One free sign-in per start keeps a site that ends every session at three a day plus one per start until the three are spent, then none.
**Revisit if:** a site locks an account for the sign-ins a burst of restarts makes.

### A Tracker's state is read from what Bowerbird holds, never from the site ([#552](https://github.com/delicatematter/bowerbird/issues/552))
**Chose:** `tracker_list` serves `standing`, `sign_in_hold` and `refused_until` from the Site session, its stored hold, the site's last answer to a key Tracker ([#1522](https://github.com/delicatematter/bowerbird/issues/1522)) and the Rate limit; Settings adds the Feed's `failing`, `unanswered_since` and `worked_at` and picks one word (vocabulary: Tracker state). A session made with an older Access, or locked by a sign-in under way, counts as none.
**Over:** a test call per Tracker; one state computed in `bowerbird-indexers`; waiting on the session's lock.
**Because:** a call to show a page spends the quota and can lock an account. The Feed lives in the Engine, which the indexers crate cannot name. A sign-in holds the lock across Site requests and Rate limit waits, so waiting could stall the page for minutes; while it runs the Tracker can still be searched, which `ready` says.
**Revisit if:** a state needs a fact only a call to the site gives.

### HTML pages read by a selector subset ([#407](https://github.com/delicatematter/bowerbird/issues/407))
**Chose:** `response.html()` gives a read-only tree; `select`, `first`, `text` and `attr` take tags, `*`, `.class`, `#id`, `[attr]`, `[attr=v]` (and `~=`, `^=`, `$=`, `*=`), joined by a space or `>`, listed by `,`. Parsed by html5ever (MIT or Apache-2.0) into `markup5ever_rcdom` and copied at once into a tree that can cross threads. A page nested deeper than 2000, or not parsed within 2 s, is refused partway; elements deeper than 256 are left out; a selector is at most 256 characters.
**Over:** `scraper` (its `selectors` and `cssparser` are MPL-2.0, which deny.toml allows only per crate); regexes over the page; a full CSS engine.
**Because:** private trackers that sign in with a form mostly list in HTML pages with no API, so a form sign-in is no use without them. html5ever parses as browsers do, so the sloppy HTML of such sites reads the same as in a browser. Pure Rust, no libc. Its tree builder takes time growing with the square of the nesting, one tag's attributes cost the same way, and the 4 MiB body cap bounds neither. The Script host cannot stop a host function, so the page is parsed in pieces and both limits are checked between them. Counting tags beforehand missed what a browser's repairs do to the nesting.
**Revisit if:** an Adapter needs a pseudo-class (`:nth-child`) or a sibling combinator; or rcdom, an unsupported test DOM, stops tracking html5ever's releases.

### A key is marked plain or percent-encoded, never transformed ([#748](https://github.com/delicatematter/bowerbird/issues/748))
**Chose:** marking looks for each Access value as it is and percent-encoded once or twice (`⟦access:passkey:pct⟧`).
**Over:** also base64, base64url, hex, SHA-1 and SHA-256 of every value of 8 or more characters (#385).
**Because:** the recorded answers echo no key transformed, and each transform was one more marker form a stored link could carry.
**Revisit if:** a site echoes a key transformed. The Fixture key scan is the net.

### An off Tracker is left out of the Indexers ([#1523](https://github.com/delicatematter/bowerbird/issues/1523))
**Chose:** a Tracker's `on: false` keeps it in Config and `tracker_list`, but leaves it out of the Indexers the engine asks. The engine then treats it as removed: no search, no Feed poll, no sign-in, its `indexer_failing` closed, and a chosen Release of it refused at the grab. `indexer_test` still calls it live when a person asks.
**Over:** an `on` check in each engine path; a grab that waits for the Tracker to come back on.
**Because:** one filter where the Indexers are built covers every path that calls a site, today's and later ones. A Tracker may stay off for good, and a Job waiting on it would hold a Title other Trackers have. A live test is how a person checks a site before switching it on.
**Revisit if:** switching a Tracker off and on again often refuses Releases someone wanted from it.

### Every Adapter has a Feed; the Tracker turns it off ([#748](https://github.com/delicatematter/bowerbird/issues/748))
**Chose:** `feed_request` is required of every Adapter; a Tracker's `check_new_releases: false` turns its Feed off. The `new_releases` Schedule and the Tracker's Rate limit pace polls, with no interval per Tracker.
**Over:** a header `feed` that excused an Adapter from `feed_request`; a Tracker's `feed_interval_minutes`.
**Because:** all three built-in sites list newest first, and two switches for one Feed, and a second pace beside the Rate limit, were more to keep than they bought.
**Revisit if:** a site has no list of its newest Releases, or one tracker needs polling much less often than the rest.

### Built-in Adapters are named for their site ([#434](https://github.com/delicatematter/bowerbird/issues/434))
**Chose:** three built-in Adapters, `tracker_one`, `tracker_two` and `tracker_three`, each with its site's `name`, `url`, `hosts` and, where a source states one, a `rate_limit`. Each header cites its public source, and every field, path and category comes from there; a `rate_limit` stricter than the source's names why in the Adapter (tracker_one: #468). `tests/script_protocol.rs` configures its own Adapters against a site of its own to test the protocol.
**Over:** Adapters per wire shape named for no site; example Adapters for made-up shapes.
**Because:** the project chose to name the trackers. Other sites are added as Config Adapters (#917, above). An Adapter per site can hold its host, categories and limit, so adding one is picking it in Settings and giving its Secret files. A shape Adapter proved nothing about any site.

| Adapter | Sign-in | Rate limit | Proven |
|---|---|---|---|
| `tracker_one` | none: `api_key` in the JSON-RPC params; `authkey`, `torrent_pass` are Link Access | 96 an hour, burst 5: at most 100 in any hour (#468) | recorded searches (#477), episode and season searches (#550) |
| `tracker_two` | `[form]`; session cookie `pass` | the settings' | recorded sign-in (to `/t`'s sign-out link), Feed and a show search (#469); the cookies a sign-in sets (#1056); film searches by IMDb id across film, TV and Documentary, and searches of every category (#628); a Want to a placed file (#527); a name with an apostrophe written `\'`, an escape JSON lacks, which `parse` reads as `'` (#1259); a session the site ended, signed in again (#632) |
| `tracker_three` | `[form]`; session cookie `pass`; `key` is Link Access | the settings' | recorded sign-in, Feed and searches (#470); the cookies a sign-in sets (#1056); a Want to a placed file (#527) |

**Revisit if:** a source changes under an Adapter (the cited commit is where to diff from).

### Tracker Two's film search also names its TV and Documentary categories ([#628](https://github.com/delicatematter/bowerbird/issues/628))
**Chose:** a `tracker_two` film search by IMDb id sends the header's film categories, every TV category and Documentary (30). `indexer_test`'s `every_category` hands an Adapter no categories; `tracker_two` then sends all 48 categories.
**Over:** the twelve film categories alone; sending no category for "every".
**Because:** recorded: the site files stand-up films under TV/x264 and documentary films under Documentary, so the film categories found neither a stand-up film nor a documentary by IMDb id. Only a search by IMDb id widens, so the TV categories bring in no same-named show; a film searched by name keeps the film categories. Prowlarr and Jackett both send their full list when no category is asked, so the site's answer to no category was never recorded.
**Revisit if:** a film turns up under another category.

### An Adapter's categories are its header's, handed in ([#647](https://github.com/delicatematter/bowerbird/issues/647), [#634](https://github.com/delicatematter/bowerbird/issues/634))
**Chose:** `feed_request` gets `feed.categories`, every header category; `search_request` gets its Kind's as `query.categories` (none with `every_category`) and the Feed's list as `query.site_categories`. `tracker_three` handed none sends `scope=every`, as the site does.
**Over:** the whole header map in every input; Adapter functions listing the header again.
**Because:** a copy in the source drifts from the header, and the Feed would fetch categories nothing maps. `tracker_two` needs more than its Kind's: a film by IMDb id names the TV categories too, and every category is the header's plus those Prowlarr lists beyond it. A list is all either Adapter reads.
**Revisit if:** an Adapter needs another Kind's categories alone.

### Every show is searched as `show` ([#927](https://github.com/delicatematter/bowerbird/issues/927))
**Chose:** a Search query's `kind` is `film` or `show`; a show tagged `daily` or `anime` says so through `air_date` or `absolute`, which an Adapter reads (`episode_tag` does). A header's `search` lists `film` and `show`.
**Over:** a header field naming the numberings a site can search by; Kinds for daily shows and anime in `search`.
**Because:** every shipped Adapter already turns `air_date` and `absolute` into words, and a site that cannot still finds the name. No shipped header listed `anime`, so no Tracker was ever asked for one (#465). Daily shows reach `tracker_three` and `tracker_two` too now, not only `tracker_one`.
**Revisit if:** a site answers an air-date or Absolute number search with junk that costs its quota.

### A Release carries no category ([#583](https://github.com/delicatematter/bowerbird/issues/583))
**Chose:** a Release carries neither the site's categories nor a Kind.
**Over:** `kind: Option<Kind>` from the header's map.
**Because:** no rule, decision or page reads one, and a site's category is a poor Kind: `tracker_two` files stand-up films under TV (#628), so the Kind would say show for a film. The Title a Release is for comes from its name and ids. A stored Release still holding `categories` reads as before; the key goes at its next write. A Listing has no `category` or `kind` either (#650).
**Revisit if:** a reader needs the site's word for what a Release is.

### A Listing carries only what Bowerbird judges by ([#439](https://github.com/delicatematter/bowerbird/issues/439))
**Chose:** no `download_factor`, `upload_factor`, `flags` or `seed_rule` (#1228: only the Tracker states a seeding rule).
**Over:** carrying a site's freeleech and internal/scene marks in case a rule wants them.
**Because:** nothing judges them. An Adapter still filling a removed field is refused, naming it.
**Revisit if:** a stated behavior prefers freeleech or internal releases.

### A Tracker One season search asks for packs, then episodes ([#550](https://github.com/delicatematter/bowerbird/issues/550))
**Chose:** category `Season` with `Season 2%`, and once its pages run out, category `Episode` with `S02E%`, as Sonarr@5c6c271 does.
**Over:** packs alone, one call.
**Because:** measured: `name` matches the torrent's GroupName, `Season 2` under `Season` (packs alone) and `S01E01` under `Episode`, so packs alone find nothing for a season not yet packed. The cost is one more call of 100 an hour. A Tracker with `pages_per_search: 1` never reaches the episodes.
**Revisit if:** the site takes an array or OR in `name`.

### Fixtures are Site responses with the Listings they yield
**Chose:** `adapters/<id>/fixtures/<case>.json` holds a Site response as `indexer_response` gives it and the Listings, `next` and drops (or typed failure) `parse` must yield; `tests/fixtures.rs` fails on an Adapter with none or a different yield. How to add one: [`tests/fixtures.rs`](../../crates/bowerbird-indexers/tests/fixtures.rs).
**Over:** raw bodies beside hand-written expectations.
**Because:** the answer is already marked by Bowerbird, so a fixture taken from `indexer_response` holds markers, never values; an expectation the Adapter writes and a person reads is quicker than one typed by hand.

### `adapter_check` runs the fixture harness's code ([#925](https://github.com/delicatematter/bowerbird/issues/925))
**Chose:** `run_recorded` runs `parse` (or `login`) on a Site response on the production Script host, and both `adapter_check` and `tests/fixtures.rs` call it. Its Hosts are the header's plus the response's own host; its drops are not counted in `bowerbird_indexer_listings_dropped_total`; an Adapter error is the answer, not an `OperationError`.
**Over:** adding the `url` host too; counting drops under the Tracker.
**Because:** a recording names the host it was made against, a mirror's included. A test of a draft must not read on the dashboards as the site changing. An agent repairing an Adapter needs the error and its line.
**Revisit if:** a recorded test must prove a host the Tracker's `url` alone allows.

### A save runs `adapter_check` before the store's write ([#1817](https://github.com/delicatematter/bowerbird/issues/1817))
**Chose:** settings_save's joint checks are async, and the Adapter's runs its fixtures before `Config::save` takes the store's one connection. It refuses on a header or source problem always, and on a failing fixture only while a Tracker that is on uses the Adapter, as the same save leaves the Trackers. Activity names the hosts a save added from `config_applied`'s `values`; nothing new is stored.
**Over:** running fixtures inside the save's store call; a field for added hosts on the stored Event.
**Because:** fixtures run Rhai for up to the Script limits each, and the store has one connection every page waits on. A fixture kept between the check and the write is the only race, and the next check sees it. The Event already holds `hosts` before and after.
**Revisit if:** keeping a fixture that fails must be refused while a Tracker that is on uses the Adapter (see #2477 below).

### A save that turns a Tracker on checks the Adapter it ends on ([#2477](https://github.com/delicatematter/bowerbird/issues/2477))
**Chose:** `check_save` checks a Tracker the save leaves on when it was not on over the same Adapter before. A failing fixture refuses it on the Tracker's `adapter`, with the Adapter's `problems`. An edit to a Tracker already on over a failing Adapter is not checked.
**Over:** checking every saved Tracker that is on.
**Because:** a Tracker already on over a failing Adapter got there by no save (a fixture kept, a new built-in). Refusing its other edits would block a fix to its Access while the Adapter's own fix is pending.
**Revisit if:** a Tracker on over a failing Adapter should refuse every edit until it is off.

### `adapter_contract` answers its one document in place of the fields ([#1818](https://github.com/delicatematter/bowerbird/issues/1818))
**Chose:** `text: true` answers only `text`: the guide, the contract as compact JSON, then the asked Adapter's YAML, fixture names, check and Trackers. Measured: 39.5 KB for an added Adapter with no fixtures, 44.4 KB for `tracker_three`, under the 48 KiB of #920. The check is run at the call; none is stored.
**Over:** `text` beside the fields in every answer; a stored last check.
**Because:** beside the fields the answer doubles to about 90 KB, past the 48 KiB an agent reads in one call. A check runs no network and the fixtures change only through operations, so a fresh one is the last one. The cost: `adapter_list` runs every Adapter's fixtures on each call.
**Revisit if:** `adapter_list` grows slow enough for a page to notice; then keep each check with its Adapter and fixtures' hash.

### `adapter_contract` gives the asked Adapter as an item, and `text` as YAML ([#1821](https://github.com/delicatematter/bowerbird/issues/1821))
**Chose:** the structured answer's `adapter.item` is the Config item as JSON. `text` keeps the YAML, a built-in's as shipped.
**Over:** `yaml` in both forms; a YAML parser in the page.
**Because:** the Adapter page shows a built-in from this answer, and the UI has no YAML parser. settings_save takes the item as JSON, so an agent saves what it read. Both forms in one answer would hold the Adapter twice.
**Revisit if:** an agent needs a built-in's YAML comments outside `text`.

### `indexer_test` calls a site live for an unsaved Tracker under its id's limits ([#918](https://github.com/delicatematter/bowerbird/issues/918))
**Chose:** an unsaved `tracker` or `adapter` runs under `indexer_id`'s Rate limit, quota and Sign-in hold, and names only Secrets under `tracker.<indexer_id>.`. With no saved Tracker of that id, its `rate_limit`, else the Adapter's, stays set on the id.
**Over:** a throwaway Rate limit per call; letting an unsaved item name any Secret.
**Because:** invariant 4: a limit made per call would grant a fresh burst on every call. A Tracker saved later under that id inherits its count. Naming another item's Secret would send it to an address the caller picked, which Config already refuses (#854).
**Revisit if:** agents test many throwaway ids and the leftover limits clutter `rate_limit_keys`.

### One scrubber and one key scan for every recorded Fixture ([#848](https://github.com/delicatematter/bowerbird/issues/848))
**Chose:** `SCRUB_RULES` in `bowerbird_http::testing` names, per folder of recorded Fixtures, the fields kept and the fields and query parameters left `as_is`. `examples/scrub.rs` writes answers through it; a test holds every file there to what the scrubber leaves and to no key by its look: 16 or more letters and digits in a row with one of each, other than 40 hex digits (an info hash).
**Over:** a scrubber and a scan per recording in a scratch folder; checking keys by name.
**Because:** each recording (#508, #537, #538, #542) wrote its own, and a scan written each time can print the key it finds, so the scan says where and how long, never the value. A key can sit where no name gives it away (a path, a magnet's `tr=`, a cookie). `-` and `_` break a run, so an episode named `N2-O2-Ar-CO2-Ne-He-CH4` is no key, and a key of short dashed parts (a UUID) is not caught either.
**Revisit if:** a source's key is short or dashed; a real site's id looks like a key: name it in `as_is`, never loosen the look.

### Fixtures from a real tracker: recorded once, scrubbed, or written by hand
**Chose:** a fixture is either taken from `indexer_response` after one call a person chose, under the Adapter's Rate limit, then put through the Fixture scrubber and labeled recorded with its date; or written by hand from the header's source and said so in the folder's README. `tests/fixtures.rs` holds every fixture's hosts to the Adapter's `url` and `hosts`. Tests never call a real site.
**Over:** recording fixtures in CI or in tests.
**Because:** a tracker bans an account, not a test run, so every real call is one a person chose.

### The last Site responses live in memory, for repair
**Chose:** each Adapter Indexer keeps its last 4 Site requests and responses, bodies cut at 256KB, read by `indexer_response`; `indexer_test` adds, per Listing, the fields read and for a dropped one its reason, field and value. A Listing page serde refuses, or one mostly dropped, fails naming the Adapter, `parse`, the field and the value. `date` hands back text it cannot read, so the contract names it. A search Listing with such a date is dropped as `bad_published_at`, not kept undated.
**Over:** storing responses; `date` returning `()`, which drops a Listing as `no_published_at` with no value to show.
**Because:** repair needs the exact bytes `parse` saw, and a stored copy would outlive the reason to keep it. Responses are marked before anything sees them, and what is kept also has every secret-named parameter (`passkey=`, `rsskey=`) redacted, since a page can carry a key no Access names. A key under any other name can still be there, so a fixture still goes through the scrubber.
**Revisit if:** repair needs a response from before a restart.

### One rule for when a Tracker is failing
**Chose:** the causes below. While failing, the Tracker has one `indexer_failing` Warning, its message holding the latest failure; a new cause also clears its dismissal, new words alone do not (#1785); `bowerbird_indexer_failing` is 1. The worker closes it with its failing once the Tracker leaves Config (#430).

| Cause | When | Raised by | Jobs wait for links | Cleared by |
|---|---|---|---|---|
| `refused` | the Adapter's `signed_out` or `challenge`; a challenge page; a 401 or 403 page, a sign-in step's too; the day's sign-ins spent | a Feed poll or search failing `forbidden` | yes | a good poll or search, or a grab |
| `changed` | the Adapter's `changed`, or the Adapter's own error: a Rhai error, a limit hit, a page serde refuses, a request off its hosts, a Feed not newest first; a page with any other 4xx but 408 and 429 | a Feed poll or search | no | a good poll or search |
| `mostly_dropped` | more than `MOSTLY_DROPPED` (half) of a page's Listings dropped | a Feed poll or search | no | a good poll or search |
| `link_refused` | 401, 403 on a Release link, but no challenge page | a grab | yes | a grab |

**Over:** the Feed's `error` alone; a Warning per failed poll.
**Because:** each cause is a person's job (a key, or the Adapter) and recurs on every call until fixed, so with no grab due nobody would hear of it. A site merely down (5xx, a timeout, 408) fixes itself, even when the Adapter cannot read its error page: the Feed's `error` and `bowerbird_new_releases_failing` say so, searches fail `unavailable`, no Warning for under an hour ([#1642](https://github.com/delicatematter/bowerbird/issues/1642)). A poll asks for no link, so it cannot clear `link_refused` (#382). `changed` and `mostly_dropped` ride on `OperationError::indexer_failing` rather than new `ErrorKind`s: to every other surface they are `unavailable`, and only the Engine acts on the cause.
**Revisit if:** an Adapter's Feed fails while its search works, which flips the Warning on each; or a site signs out its Feed while its links still work.

### An hour unanswered is one Warning ([#1642](https://github.com/delicatematter/bowerbird/issues/1642))
**Chose:** a Feed poll or search failing `unavailable` with no failing cause and no Rate limit wait goes unanswered. The first one stores `unanswered_since` beside the Feed, for a Tracker with a Feed or without. The row reads Not answering at once. A failure an hour or more after it raises one `tracker_unavailable` (`UNANSWERED_FOR`). Any answer clears both: a page, a link, or a failure with a cause, such as a refused key.
**Over:** a Warning at the first failure; a setting for the hour; the row reading the Feed's last poll alone.
**Because:** a site down for minutes fixes itself, as the rule above says. A night of reset connections does not, and nobody heard of it. An hour spans several Feed polls. A Tracker with no Feed is called only by searches, so its failed searches must count the same. The check runs at a failure, so a Tracker searched once a day raises at its next failed search.
**Revisit if:** a Tracker is searched so rarely that the Warning comes too late to matter.

### A day of refusals is the same Warning ([#3201](https://github.com/delicatematter/bowerbird/issues/3201))
**Chose:** a Feed poll or search a Tracker asks to wait (a 429, a 503, the pause after one) stores `refused_since` beside the Feed. A refusal a day or more after it (`REFUSED_FOR`) raises the same `tracker_unavailable`, and sets `unanswered_since` to that first refusal. Any answer clears both. A spent daily quota stores nothing. A Feed poll that meets a pause waits as one that meets a spent quota does: `waits_until` in `feed_list`, no `error`.
**Over:** a second Warning kind; the hour of an unanswered Tracker; a timer that looks at waiting Tasks.
**Because:** a waiting search is no failure (#3179), so a Tracker with no Feed that answered 503 for days told nobody. Sites slow callers down for hours and then recover, so an hour is too soon. A waiting search asks again at most an hour after each refusal, so the check at a refusal is soon enough. The quota resets by itself.
**Revisit if:** a site is known to slow callers for longer than a day.

### A 4xx page is an answer ([#1652](https://github.com/delicatematter/bowerbird/issues/1652))
**Chose:** when `parse` throws nothing typed, or only `site_said`, a page's 4xx decides, per the table above. 401 and 403 read as `signed_out`: a form session signs in again once; a Tracker with no form sign-in reads Refused. The Adapter's `signed_out`, `challenge` and `changed` still win. A sign-in step reads the same when `login` throws on a page that is not 2xx ([#1656](https://github.com/delicatematter/bowerbird/issues/1656)). There a 401 or 403 is a refused sign-in, held as `login`'s `signed_out` is. A challenge page reads as `challenge` before the status rule (#1688).
**Over:** trusting `site_said` on any status; asking each Adapter to sort 4xx itself.
**Because:** the built-in Adapters throw `site_said` on any status but 200. A 404 after a site moved then read as Not answering, and after an hour as an outage. Nothing fixes that but a person. 408 and 429 are the site asking for patience.
**Revisit if:** a site answers a 4xx for an outage, such as 404 during maintenance.

### A challenge page is no refused key ([#1688](https://github.com/delicatematter/bowerbird/issues/1688))
**Chose:** a page with `cf-mitigated: challenge` is a challenge page, whatever its status (`bowerbird_http::is_challenge`). A Feed or search page reads as `challenge`, unless the Adapter threw something typed. A form session is not signed in again, and a key Tracker does not read Refused. A sign-in step answered with one stops as a challenge, held only once the Access went out. A Release link, a metadata source or Sonarr answering one is down (`HttpError::Challenge`).
**Over:** sniffing the page body; leaving each Adapter to spot one.
**Because:** Cloudflare sends a challenge as a 403, which read as a refused key. Signing in again cost one of `SIGN_INS_PER_DAY`, and a challenged sign-in POST then held the Tracker. Cloudflare names a challenge in this header ([Detect a Challenge Page response](https://developers.cloudflare.com/cloudflare-challenges/challenge-types/challenge-pages/detect-response/)), so one check covers every Adapter. A Feed or search challenge recurs every poll until a person asks the site, so it raises the `refused` Warning. A Release link is retried as down: the same site's Feed or search pages already raise that Warning.
**Revisit if:** a site's check in front sends no such header.

### Release id rule C
**Chose:** `ReleaseId::with_site_id` hashes the Tracker's id, the name and, when the Listing has one, its `site_id`; without one the bytes hashed are exactly `ReleaseId::of`'s.
**Over:** `(indexer, name)` alone, which takes a same-name re-upload as seen; `(indexer, site_id)`, where a renamed torrent keeps the old judgment and a reused id hides a new one for 14 days.
**Because:** every distinct torrent gets its own id.
**Revisit if:** a site changes its ids for the same torrent.

### A Listing that breaks the contract is dropped; a page mostly dropped fails
**Chose:** each Listing is checked field by field and dropped with a reason (counted in `feed_list`, `indexer_test` and `bowerbird_indexer_listings_dropped_total`); a misspelled field, an Adapter error or more than half the Listings dropped fails the whole page, so nothing from it is judged. A Feed page not newest first fails the poll; each page is checked alone.
**Over:** passing what parses; sorting a Feed quietly; checking across pages, which failed every poll of a busy site paged by number, whose next page repeats the last Listings of this one (#422).
**Because:** `Read::page` stops at the first older Release, so an unsorted page would end polls early in silence, and an Adapter out of step with its site should be loud, not thin. A repeat across pages is harmless: `Read::page` drops it by id.
**Revisit if:** a site legitimately mixes good rows with many it cannot describe.

### Rate limits live in the HTTP client; a Tracker's is written ahead to the Store ([#385](https://github.com/delicatematter/bowerbird/issues/385))
**Chose:** a token bucket per service in the shared `HttpClient`. For a Tracker, its next due time, pause and daily count go to `indexer_rate_limit` up to 5 calls ahead (at most its `at_once`): the row is written, before the call goes, only once a call passes what is stored. Saves keep the later value of each field. A clean stop then stores the exact state in place of the one written ahead, and no turn is given after (#3151). A restart reads the row on the Tracker's next call or `tracker_list`. Metadata sources and Import sources stay in memory.
**Over:** in memory alone; a write on every call; a write on shutdown alone, or on a timer.
**Because:** a tracker counts what it was sent, not what Bowerbird remembers. Without the row a restart sends a fresh burst and starts the daily count again. Writing ahead costs one small write per 5 calls. In exchange, a crash can cost up to 5 calls of waiting and of the day's quota, but never grant one. Writing on shutdown alone or on a timer loses everything in a crash. An Indexer is rebuilt when a save replaces the Indexers or Adapters, and `indexer_test` builds its own, so only the shared client sees all of them. The cap stops a far-future Retry-After from silencing a Tracker for days; one call an hour is still polite. Engine searches run inline in the tick, so a queued search delays the tick rather than piling up. A failed save is logged and calls go on under the limit in memory. A row that cannot be read (a store error, or a body missing a field) refuses the Tracker's calls: going on would grant the fresh burst and quota the row exists to prevent (#614). A store error clears when a read works; a body serde cannot read stays until the store is wiped.
**Revisit if:** several Bowerbird processes share one Tracker account (the row is read once per process), or crashes are frequent enough that 5 calls each matter to a small `daily`.

### A daily quota resets at 00:00 UTC and refuses at once
**Chose:** `rate_limit.daily` (`100/d`) counts a Tracker's calls of every kind (Feed, search, sign-in, each link hop) from 00:00 UTC on Bowerbird's clock. Once it is spent, a call fails at once: `Tracker x: daily quota of 100 spent, resets in 5 hrs 3 mins`. A Feed that meets it waits: `quota_resets_at` in `feed_list` and on the `new_releases` run, no `error` (#3145). `tracker_list` shows `used` (calls made), `reserved`, `left`, `kept_for_feed` and `resets_at`; the Tracker's page the same.
**Over:** a rolling 24 hours; queueing the call until the reset.
**Because:** a fixed instant needs one count and one day number per Tracker. A rolling window would need a time for every call. A wait of hours would hold a Feed poll or a tick that has other work to do, and the poll and search loops already try again on their own schedule.
**Revisit if:** a tracker counts a rolling day and Bowerbird runs close to its quota (set `daily` one `at_once` below the tracker's number).

### A search its Tracker's limits hold back waits as a Task ([#3179](https://github.com/delicatematter/bowerbird/issues/3179))
**Chose:** `search_wait` says why a Tracker takes no search now and until when: a pause, a next turn past the longest wait, a spent quota. A Job no Tracker took ends canceled, and one some took ends as usual. Either way what is left, its Parts and the Trackers still to ask, is written on the Title's `title.search` Task in the transaction that ends the Job. The Task stays queued with `waits`; the queue skips it, and reads the waits again when the first ends, at most a minute apart. A site's 503 with no Retry-After pauses a Tracker as a 429 does. Pauses in a row double, from a minute to an hour.
**Over:** the Job staying running until the Tracker answers; a new Job state; failing and leaving it to the Schedules.
**Because:** a running Job holds its Parts, so a Feed's Release could not start one, and what the other Trackers found would wait. The queue already survives a restart, shows on every page and can be canceled. A Schedule reaches a held film only when the backlog search does, which may be weeks.
**Revisit if:** a search waits for days on one Tracker while the others could be asked again.

### A call that never connects spends no quota ([#1523](https://github.com/delicatematter/bowerbird/issues/1523))
**Chose:** a request that fails to connect (DNS, refused, connect timeout, TLS) gives its charge back to the day's quota. Its turn of the pace stays spent. Any answer counts, even a 5xx.
**Over:** counting every turn.
**Because:** a site out of reach could spend its whole quota on calls it never saw, then stayed refused for the rest of the day once it came back. With the pace still spent, an unreachable site is not asked faster.
**Revisit if:** a tracker counts a connection that failed in TLS.

### A Tracker's proxy is its own; no client reads the proxy environment ([#1763](https://github.com/delicatematter/bowerbird/issues/1763))
**Chose:** a Tracker's `proxy` builds that Tracker's own HTTP client, which shares every Rate limit with the rest. Sign-in, Feed, search, link fetch and `indexer_test` all use it. An https request goes through a CONNECT tunnel, so TLS is verified end to end. A proxy that is down or will not open the tunnel fails at connect: the site never saw the call, so it costs no quota and no sign-in. The error names the proxy. No client reads `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY`: metadata, the download client, Sonarr and Radarr always go direct. The address is `http://host:port` alone.
**Over:** a global proxy setting; reqwest's default of reading the environment; SOCKS or an https proxy; a user and password in the address.
**Because:** a site may be reachable only through a proxy. A local proxy that splits the hello fixes it for that site, and every other host must stay direct. The environment can only send every host through one proxy. A proxy that holds no credential is no Secret, so it is a plain field.
**Revisit if:** an http:// Tracker needs a proxy. reqwest sends it a plain proxy request, not a tunnel, so a proxy's refusal there reads as the site's own 403.

### After a crash, calls charged ahead are served as `reserved`, not `used` ([#826](https://github.com/delicatematter/bowerbird/issues/826))
**Chose:** the row also keeps `quota_made`, the calls made by that write. After a crash `used` is that count and `reserved` the rest of the charge; both count against `left`. The Tracker's page says it as "lost to a crash". A clean restart reserves none, but keeps what a crash that day did. A row without `quota_made` reads every charged call as reserved.
**Over:** serving the charge as `used`, which read 4 calls as 7; a write on every call.
**Because:** the charge must stay (a restart never grants a call), but a reader counting calls must not be told calls happened that did not. A call made in a burst after the last write is not in the row, so it reads as reserved: `used` plus `reserved` never misses one.
**Revisit if:** someone needs the exact count across a crash mid-burst.

### Searches leave a Feed its share of the daily quota ([#3151](https://github.com/delicatematter/bowerbird/issues/3151))
**Chose:** a search's calls, its sign-in included, go through `HttpClient::search_turn`. It refuses once the calls left are the Feed's share: the polls to go before 00:00 UTC at `new_releases`'s interval, times the pages the last poll read. The limiter counts the share as it gives the turn, so searches at once cannot take from it. Feed polls and link fetches take any call left. The share is 0 with `new_releases` or `check_new_releases` off, and when a whole day's polls need the whole quota.
**Over:** the most pages a poll may read (10): 960 calls a day, so a 600/d quota would never search; a setting for the share; two quotas.
**Because:** a missed poll loses new Releases for the rest of the day, while a search can wait. The pages a poll read last is what the next one most likely reads. A quota that cannot fit a day's polls would otherwise stop every search, every day.
**Revisit if:** polls often read more pages than the one before, so the last polls of a day still wait.

### A Feed is paged back to a Cursor
**Chose:** the Adapter's `feed_request`, newest first, one page per request. A poll stops at the Cursor or at a Release published before it, at an empty page, or after 10 pages; a first poll reads one page. Not reaching the Cursor opens a Gap.
**Over:** reading a fixed number of pages each poll.
**Because:** stopping at the Cursor makes a quiet poll one request. The publish date also stops a poll whose Cursor the site has since deleted, which would otherwise read every page and open a false Gap. Polls run in a loop of their own, so one waiting on the Rate limit never holds up Jobs.
**Revisit if:** a site's newest list skips Releases its search has.

### Seen Release ids are forgotten after 14 days
**Chose:** a table of every Release id a Feed showed, pruned at each poll to the last 14 days (`feed::SEEN_FOR`), not a setting.
**Over:** keeping them forever; judging only what is newer than the Cursor.
**Because:** a busy Tracker shows thousands a day, and a Release older than a Cursor never comes back through a Feed. Pages after a Gap overlap what an earlier poll read, which the table filters.
**Revisit if:** Feeds resurface old Releases under their old names.

### A link turned down with 401 or 403 is the Tracker failing
**Chose:** `forbidden` from the Indexer's link fetch is `link_refused` (table above); the Job waits, the Feed's `failing` shows why, and Jobs from it try again ten minutes later.
**Over:** refusing the Release, as every other 4xx does; storing it in the Feed's own `error`.
**Because:** a wrong or expired key would refuse every Release from that Tracker in turn until Parts need help, and fixing the key would not bring them back. A Feed can still work with links turned down, so the failure must not send the Tracker to daily searches.
**Revisit if:** a site answers 403 for one Release it withholds, not for a bad key.

### Who saved a Config Adapter is read from the event log ([#923](https://github.com/delicatematter/bowerbird/issues/923))
**Chose:** `adapter_list` serves each Adapter's `origin` and, for a Config item, `by` and `saved_at` from the newest `config_applied` that wrote it.
**Over:** storing the saver in the item or in a table of its own; rewriting stored Events to the new kind.
**Because:** `config_applied` already records every save with its Caller, and the item file stays what an agent wrote. The store is frozen, so an Event keeps the kind its build wrote. The cost: once [Retention](wants.md) prunes that Event, `by` is absent; a file edited by hand after a save still names the earlier saver.
**Revisit if:** the operator needs the saver of Adapters older than the event log.

### A built-in Adapter is never replaced in place ([#1815](https://github.com/delicatematter/bowerbird/issues/1815))
**Chose:** `Adapter::refuse_id` refuses a built-in's id at save and at load. A file an older build saved under one is refused, and its Trackers run the built-in until the operator renames the file and repoints them by hand.
**Over:** a first start that moves each such file to `<id>-own` and rewrites its Trackers (the issue's plan).
**Because:** a start should not rewrite a person's files. One check at both doors keeps a copy and its built-in side by side, with no Reset that brings a shadowed built-in back.
**Revisit if:** an instance with users holds a file under a built-in's id.

### Links at rest hold Secret markers, found by value
**Chose:** as a Release is parsed, each of the Tracker's secret values in its link or info URL, plain or percent-encoded once or twice, becomes a marker (`⟦access:api_key⟧`). `Access::fill` puts it back only inside the Indexer's fetch. Errors and logs about a Tracker go through `bowerbird_http::redact`: its values first, then parameter names as a second net.
**Over:** redacting by parameter name; keeping the raw link and hiding it per call site.
**Because:** a passkey can sit in a path, a `;tp=` parameter or a magnet's `tr=`, where no name gives it away, and a marker is reversible where `REDACTED` is not. With `DownloadLink` holding only the marked form, a new place that stores or shows a link cannot leak. A marker for a value the Config no longer gives is `forbidden`, so its Jobs wait for the key, not refuse.
**Revisit if:** a site transforms the key before putting it in links in a way the marker transforms do not cover.

### A link's query value is a key unless the Adapter says it is not ([#936](https://github.com/delicatematter/bowerbird/issues/936))
**Chose:** a header's `plain_params` names the query parameters a site's links and info URLs carry that are no secret (`id`, `action`). Every other query value, a nameless query part, a userinfo and a magnet's `tr` must be markers, or the Listing is dropped (`bad_link`, `bad_info_url`) with those places shown as markers of their names. An Adapter that declares nothing keeps only links whose query is all markers. Names match exactly as the link spells them. A magnet's `xt`, `dn` and `xl` are always plain; any other magnet parameter (`ws`, `xs`, `tr.1`) must be listed. Stored Releases are not rewritten: the only Adapters that ever stored any are the built-in ones, whose links were already all markers or plain.
**Over:** a list of secret names (`passkey`, `torrent_pass`), which misses the one a site invents; storing only the site's id and having the Adapter rebuild the link at fetch, which adds an Adapter function per site; marking the unknown value and learning it in memory, which fills a per-link value such as `id` with another link's after a restart.
**Because:** invariant 6: the safe default is the one that stores nothing an author forgot. Dropping tells the author at `indexer_test`, and fetching needs no new step. A key in a path segment cannot be told from a torrent's name, so only the Tracker's own values and Link Access are found there.
**Revisit if:** a site puts a key it never gives Bowerbird in a link's path.

### The Indexer fetches its own link
**Chose:** `IndexerProtocol::fetch_link` gives the Download client a torrent file or a magnet; the HTTP client follows redirects by hand, every hop under the Tracker's Rate limit, the Tracker's headers only to the link's own origin, and no `Referer` anywhere. A Release whose Tracker left Config is refused.
**Over:** the Download client GETting the link itself; reqwest's own redirects.
**Because:** a site that wants its cookie or a header on the download only works this way, and the secrets stay with the Indexer. reqwest keeps custom headers across hosts and sends the previous address, key and all, as `Referer`. Without its Tracker a marked link cannot be filled, and a Job waiting for a removed Tracker would wait for good.
**Revisit if:** removing and re-adding a Tracker while its Jobs are mid-grab turns out common.

### A fetched torrent file is checked against the listed hash
**Chose:** when a Listing gives `info_hash` and the fetched torrent file's hash differs, the Release is refused (`wrong_torrent`) before the client sees it. The hashes are compared by `TorrentHashes::matches`. A magnet and a file that is no torrent are not checked.
**Over:** comparing only v1 hashes; also checking a magnet's `xt`.
**Because:** a site may list a hybrid or v2 torrent by either hash, and a cut v2 hash is how libtorrent and qBittorrent show one. A magnet is the Listing's own link or one the site redirected to, never a file served in place of another; a non-torrent the client refuses already.
**Revisit if:** a site redirects a link to a magnet of another torrent.

### A category's audio language rides on the Listing ([#1781](https://github.com/delicatematter/bowerbird/issues/1781))
**Chose:** a Listing's optional `language` names the audio language its Category states. The Release keeps it as `category_language`, and so do a Feed reject and a file placed from it. A Release read through `Parser::parse_release` holds it beside the languages its name states (#2499). Tracker Three's `_hun` categories set `hungarian`.
**Over:** the Adapter writing the language word into the name; passing the category itself for Bowerbird to map.
**Because:** the name is the Release's id and what a person and the Download client see, so it stays the site's. A category means nothing outside its site; only the Adapter knows which ones state a language.
**Revisit if:** a site's category states more than one audio track.

### An Adapter names the dub its site adds to the original
**Chose:** a header's `added_dub`, `hungarian` on Tracker Three. The Release keeps it, and so does all that is stored from it. `ReleaseLanguage::of` adds the original to a Release stating that language alone.
**Over:** taking an unsure language only when nothing else is found; the Adapter writing `original` per Listing.
**Because:** on some sites files named `HUN` alone hold English too, and the name does not say so. The file's audio tracks decide after the download. Only the parser reads the name's languages, so the Adapter cannot tell per Listing.
**Revisit if:** many such downloads are refused as `wrong_language`.

### A Release keeps its category as the site writes it ([#2814](https://github.com/delicatematter/bowerbird/issues/2814))
**Chose:** a Listing's optional `category` is the site's own text for it: Tracker Three's `hd_dub`, Tracker Two's `22`, Tracker One's `Season`. The Release and its `judged` step keep it; `release_explain` shows it.
**Over:** a readable name per category in each Adapter's header.
**Because:** it answers one question, which category a language verdict came from, and the site's text is what `category_language` was read from. A name table per Adapter is upkeep no verdict reads.
**Revisit if:** a page shows the category to a person.

### A category that says only "not English" is the language `not_english` ([#1795](https://github.com/delicatematter/bowerbird/issues/1795))
**Chose:** a Language `not_english`, set by a Listing's `language`. It is a dub of a Title whose own languages are all English, and the original of any other. `engine.languages` does not offer it.
**Over:** a second Listing and Release field beside `language`.
**Because:** every reader (the Rule, the ranking, an upgrade, Compare, a placed file) already takes a Release's language from `category_language` through `Languages::audio`: one judging place, no new stored field. The cost: one Language a person cannot pick.
**Revisit if:** a category names a few languages but not which, such as "Nordic".

### Used for is a list of Placement rules ([#1526](https://github.com/delicatematter/bowerbird/issues/1526)); a Tracker's liking is two numbers ([#2657](https://github.com/delicatematter/bowerbird/issues/2657))
**Chose:** a Tracker's `search_for` is a list of Placement rules, as a Media path's `placement`. The Kinds its Adapter's `search` lists bound it; a person's rule narrows it. `film_points` and `show_points` add to the score of each Release it lists for that Kind, and to a file it gave (BEHAVIORS 4.11). A Feed's Release a Tracker is not used for is kept as a Feed reject, `passed_over`.
**Over:** a rule shape of their own; `preferred_for` rules as a rung right after Level, which no size, HDR or other point could outweigh; folding a liking into a Tracker's tie-break number; dropping such a Feed Release unkept.
**Because:** one shape matches one way and gets one form on the page. A number weighs against the other points on one scale, so a liked Tracker wins inside a Level unless a copy elsewhere is clearly better. Two numbers, one per Kind. `tracker_one` lists only `show`, so it stays out of film searches with no setting. Unkept, Compare would read a grab from that Tracker as not seen. A saved `preferred_for` is an unknown key: it refuses the start, so the liking is set again as a number.
**Revisit if:** a Tracker needs a condition a Kind and Tags cannot say.

### A seeding rule lives only on its Tracker ([#1217](https://github.com/delicatematter/bowerbird/issues/1217))
**Chose:** a Tracker's `seeding` is the one place a rule is stated; with none, Unmanaged. Managed needs a ratio or a seed time; `seed_time: 0s` is how to remove at once.
**Over:** an Adapter header stating its site's rule for a Tracker to follow when it sets none, as `rate_limit` does; Managed with nothing checked meaning remove at once.
**Because:** one place to look, and the project asked for a setting per Tracker. An empty Managed was the one switch that could empty a Tracker's downloads by accident.
**Revisit if:** sites ship Adapters whose hit-and-run rule people keep copying by hand.

### An Adapter names its Search terms ([#1856](https://github.com/delicatematter/bowerbird/issues/1856))
**Chose:** `search_request` may set `terms`, the words it asks the site, which is never sent. Before each search the Engine asks the Adapter for the same first page and keeps its `terms` on the Search step with the Releases it brought (#2636).
**Over:** `IndexerProtocol::search` answering its terms beside its Releases; showing the request URL.
**Because:** `search_request` is pure, so the second call returns what was sent (the Engine asks with `every_category` off, which holds while no Adapter puts categories into its terms), and only the Adapters and the Engine learn a new method. A URL hides the words among categories and markers; only the Adapter knows which parameter holds them (`words` on Tracker Three, a JSON filter on Tracker One).
**Revisit if:** an Adapter's `search_request` depends on something besides its input.

### A film not found by id is asked by name, by the Adapter's own words ([#2636](https://github.com/delicatematter/bowerbird/issues/2636))
**Chose:** a film query with an id that brings nothing is followed by the same query with no ids. It is sent only when the Adapter names `terms` for it that differ from the first query's.
**Over:** a header flag saying the Adapter searches by id; asking by name first; asking both every time.
**Because:** the Adapter alone decides whether ids reach the site, and `search_request` is pure, so equal terms mean the same request. No header grows a field, and an Adapter that ignores ids is asked once. The id search stays first: it brings no other film of the same name.
**Revisit if:** an Adapter that searches by id names no `terms`: it gets no name search.

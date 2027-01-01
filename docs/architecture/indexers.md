# Adapters

This doc records what an adapter is, what it may do, and how Bowerbird checks one. Read it before you change the adapter contract, the header, a listing's fields, the fixtures or the shipped adapters. Adapters live in people's config, out of reach of a new build. A careless change here breaks them, or lets a key reach a place it can leak from.

What a tracker does while Bowerbird runs (sending, signing in, failing, limits, feeds, links) is in [trackers.md](trackers.md). How a script runs is in [plugins.md](plugins.md#scripts). The steps to add an adapter are in [adapters.md](../adapters.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/adapter-contract-dark.svg">
  <img src="../diagrams/adapter-contract-light.svg" alt="Bowerbird hands an adapter a feed page or a search. The adapter describes a site request with markers in place of keys. Bowerbird sends it to the allowed hosts with the keys filled in, turns the keys in the answer back into markers and hands it to parse. Each listing parse returns is checked: a good one becomes a release, a bad one is dropped and counted. A page with more than half dropped fails whole.">
</picture>

An adapter only converts. It turns a question into a site request, and a site response into listings. Bowerbird does the rest: it sends, waits, signs in and holds the keys. So one set of limits covers every site, and an adapter can be tested exactly on recorded answers.

## What an adapter is

### A tracker is read through an adapter, and nothing else
**Chose:** a tracker names its `adapter`. There is no choice of protocol. The `tracker` kind lives in `bowerbird-indexers`.
**Over:** Torznab as a protocol of its own beside adapters; the kind in core.
**Because:** Torznab is an adapter too, like UNIT3D and NexusPHP. A second protocol costs a crate, fields hidden per protocol in Settings, and checks that keep each protocol's fields off the other. Core cannot name a `Secret` or a `RateLimit` without depending on settings and the HTTP client.
**Revisit if:** an adapter cannot describe a site's answers.

### Adapters convert, Bowerbird fetches
**Chose:** an adapter is pure functions. `feed_request(feed)` and `search_request(query)` describe a site request. `parse(response)` returns a listing page. Its header is data, checked when the config item is saved. The adapter says only if there is a `next` page. Bowerbird [decides how many it reads](trackers.md#a-feed-is-paged-back-to-a-cursor).
**Over:** an adapter that fetches through a host function; a declarative format like Cardigann's.
**Because:** an adapter that never sends cannot break the rate limit, loop over a site or see a secret. A fetch inside a script would also escape its wall-time check ([plugins.md](plugins.md#wall-time-is-checked-between-operations)).
**Revisit if:** a site needs a conversation that a request and its answer cannot describe. A form sign-in is one, and `login` describes it one request at a time ([trackers.md](trackers.md#signing-in)).

### What differs between sites is a variable
**Chose:** an adapter's `variables` name what differs between its sites, and each tracker fills them in.

- One adapter so serves every site of the same software or protocol.
- The header of an adapter for one site holds the site's address and rate limit, so a person types only the key or sign-in.
- The `example-*` adapters are made up, and exist only in test builds (the `testing` feature). They hold what every shipped one is held to.

**Over:** one adapter with a template language in the tracker's settings.
**Because:** a template in settings is a second language beside Rhai, with less to check it.
**Revisit if:** sites of one software differ in more than values.

### A site's RSS feed is read by two adapters, one with a search
**Chose:** the `rss` adapter reads a site's personal RSS feed. The address after the tracker's `url` is one secret, `feed`. The key in it is a second one, `key`. Its `search` is empty, so the tracker brings the newest releases alone, and its page says Not searched. A second adapter, `rss-search`, also searches, for NexusPHP up to 1.9.6.
**Over:** the address in a plain value with a place left for the key; learning the key from the address; one adapter with a switch for the search; a web page adapter for each kind of software.
**Because:** a person pastes the whole address, key and all, and a plain value would store it in plain text. A link may hold the key in its path, where only its value gives it away, so Bowerbird must know the key by itself. A header's `search` is one for every tracker. NexusPHP turned the feed's search off in 1.9.7 and answers its newest releases instead, so a site on it must use the first adapter. Many programs have such a feed, and it needs no sign-in. The adapter makes NexusPHP's download link again from the id, because the feed's own ends after an hour.
**Revisit if:** an adapter can leave its `search` to each tracker. Then the two are one.

### A Prowlarr's sites are ordinary trackers
**Chose:** `prowlarr.url` and `prowlarr.api_key` connect one Prowlarr. The `prowlarr_sync` schedule reads its list (`/api/v1/indexer`) and writes a `tracker` config item for each enabled torrent site with films or shows. It uses the Torznab adapter at `<address>/<number>/`. The item's `prowlarr` holds that number.

- Prowlarr sets the item's `name`, `url`, `adapter`, `variables` and `api_key`. Every other field is the person's, and a refresh keeps it.
- Each address is built from the one the person typed, never read from Prowlarr's answer. Each tracker holds a copy of the key as its own secret.
- A tracker keeps its id by its number. When the address changed too, the name must match as well: numbers of another Prowlarr are other sites.
- A list that did not arrive whole changes nothing.
- Each refresh keeps the sites that are on and are no trackers, with the reason (`prowlarr_left_out`), for `tracker_list`. They are stored because the next refresh after a restart can be an hour away. Which tracker reads one is not stored: `tracker_list` asks `read_by` over the trackers of now, so a rename or a delete shows at once. It needs the site's address, which is kept only where a shipped adapter reads the site. The line of any other names no tracker.

**Over:** one tracker for all of Prowlarr; a kind of tracker of its own, held in memory; trackers that name `prowlarr.api_key`.
**Because:** as ordinary items they get priorities, limits, feeds, tests and history from code that exists, and nothing else has to know Prowlarr. One tracker for all would mix sites whose seeding rules and points differ. A config item may name only its own secrets ([secrets.md](secrets.md#a-field-names-only-a-secret-of-its-own)), and an exception would open that rule.
**Given up:** switching a site off in Prowlarr drops the settings its tracker had here.
**Revisit if:** people run more than one Prowlarr, or lose settings by switching sites off there.

### A site moves off Prowlarr by an edit of its tracker
**Chose:** each refresh keeps, for every site a shipped adapter reads, that adapter with the site's address and categories (`prowlarr_direct_site`), and `tracker_list` gives it as the tracker's `direct`. Move to Bowerbird drafts the same config item with them and without `prowlarr`, and a plain `settings_save` stores it.

- The tracker keeps its id, so its history, points and rules stay.
- One function says which tracker reads which site: `read_by` in [`same_site.rs`](../../crates/bowerbird-indexers/src/same_site.rs). A tracker reads one site at most. The site at its own host goes first, then one above or below it. A Torznab site is its whole address, because one server can hold many. A feed needs its whole address, its name in Prowlarr or its number there, because one site can have many. The move writes that name on the tracker (`prowlarr_feed`), and each refresh keeps it current, so it outlasts a rename here and the connection.
- A refresh skips a site read that way. `prowlarr_test` plans the same refresh over the saved trackers and the `trackers` given with it, and lists what it would add, so setup's list is what Next brings in. `import_get` marks the offers read that way with `here`. The page decides none of it.
- Where a site has a tracker each way already, both stay.
- Prowlarr gives user names and some keys unmasked, and hides the keys of the sites it reads with code of its own and of Torznab sites. `direct.keys` names what it gives, and the page sends `{"prowlarr": <its number>}` in place of the value. The server reads the key at the save or the test ([secrets.md](secrets.md#a-key-can-come-from-prowlarr)). The person types any other.
- Prowlarr names a site's categories and does not say which it counts as films or shows, so their names decide, and the form shows the result.

**Over:** an operation of its own that imports; a second tracker beside Prowlarr's; importing every covered site at once.
**Because:** many sites need a key Prowlarr does not give, so each is one form anyway. A second tracker would start with no history and search the site twice.
**Exception:** this is the one import that works after setup ([import.md](import.md#radarr-and-sonarr-are-read-at-setup-or-when-asked-only-shadow-follows-them)).
**Revisit if:** people move many sites and type the same thing many times.

### A shipped adapter is an ordinary item that releases improve
**Chose:** a new install has each adapter of `SHIPPED` in `config/adapters.yaml`. From then on it is edited, replaced and removed like one an agent added. A release changes one by [a patch](config.md#an-update-compares-each-field-with-what-was-shipped).

- One that was removed stays removed. Add puts it back.
- A `source` that a person edited and a release changed stays the person's, with a warning that shows both.
- `differs_from_shipped` says that the two differ or that a shipped fixture is removed, and Restore default puts the shipped one back.
- The recorded answers of a shipped adapter stay in the binary. The store holds the ones a person kept.

**Over:** read-only definitions that the binary keeps beside config; a copy that names its source and its hash.
**Because:** built in means only that a new install has it. A site that changes breaks an adapter for everyone, so its fix must reach each install that did not edit it.

### Agents add adapters through operations alone
**Chose:** an agent reads `adapter_contract`, checks with `adapter_check` on recorded answers, tests one page live with `indexer_test`, and saves an `adapter` config item. The adapter runs on the same host and under the same limits as a shipped one. [adapters.md](../adapters.md) walks through it with a made-up site, and a test runs every block on that page.
**Over:** shipped adapters only; a store or folder of its own for added ones; a version field.
**Because:** a person can then use any site without waiting for a new Bowerbird. Config already has one write path, which logs its caller. The contract only grows, so there is no version to check.
**Revisit if:** a site needs what the contract lacks, such as a host function or a sign-in `login` cannot describe. Add it to the contract.

### Who saved an adapter is read from the event log
**Chose:** `adapter_list` gives `by` and `saved_at` from the newest `config.updated` event that wrote the adapter.
**Over:** storing the saver in the item, or in a table of its own.
**Because:** `config.updated` already records every save with its caller, and the item's file stays what an agent wrote. The cost: once [retention](wants.md) prunes that event, `by` is absent. A file edited by hand after a save still names the earlier saver.
**Revisit if:** someone needs the saver of an adapter older than the event log.

## The contract

### The contract is served from the tables the host runs on
**Chose:** `adapter_contract` builds its answer from the tables and types the host itself uses. A test fails when a registered host function is missing from it. The guide holds one whole example adapter, and `shipped` names the others. Asked for by id, an adapter comes alone, without the guide and the contract. A test holds the guide and the contract together, in both forms, under 56 KiB, about 16,000 tokens.
**Over:** a contract written by hand in docs; every shipped adapter in each answer; the guide and the contract beside each adapter.
**Because:** agents write adapters against it, and a second copy drifts from what the host does. The limit keeps it to what an agent reads in one call. An adapter beside them took that room from the guide, and an agent that asks for one has often read the contract already. The cost: an agent that wants both makes two calls.
**Revisit if:** the guide and the contract alone pass the limit.

### The contract only grows
**Chose:** `crates/bowerbird-indexers/contract.json` holds the functions (when each is needed, and its input and output schemas), the signatures of host functions and failures, and the header's schema. `the_contract_only_grows` fails on anything removed or retyped. It also fails on an addition until the file is written again. Doc text, type names and `limits` are left out.
**Over:** a version for the contract; a snapshot of the whole answer.
**Because:** adapters live in people's config, not here. `Listing` and the header refuse unknown fields, so a removal would break a saved adapter only when it next runs. Doc text and type names break nothing. Limits are numbers the host may tune; a lower one fails an adapter loudly.
**Revisit if:** a change must break adapters. Bowerbird then has to say which saved ones it breaks.

### `text: true` answers one document in place of the fields
**Chose:** with `text`, the answer is only `text`: the guide, the contract as compact JSON, then the asked adapter's YAML, fixture names, check and trackers. Without it, `adapter.item` is the config item as JSON. The check runs at the call, and none is stored.
**Over:** `text` beside the fields; both forms of the adapter in one answer; a stored last check.
**Because:** both together would be about 90 KB, past what an agent reads in one call. `settings_save` takes JSON and the UI has no YAML parser, so the item comes as JSON. A check calls no site, and fixtures change only through operations, so a fresh check is never out of date. The cost: `adapter_list` runs every adapter's fixtures on each call.
**Revisit if:** `adapter_list` gets slow enough to notice on a page. Then keep each check with a hash of its adapter and fixtures.

### HTML is read by a small set of selectors
**Chose:** `response.html()` gives a read-only tree, with `select`, `first`, `text` and `attr`. A selector takes tags, `*`, `.class`, `#id`, `[attr]` and `[attr=v]` (also `~=`, `^=`, `$=`, `*=`), joined by a space or `>`, and listed with `,`. html5ever parses the page into `markup5ever_rcdom`, which is copied at once into a tree that can cross threads. The limits:

| Limit | Past it |
|---|---|
| 2000 levels of nesting while parsing | the page is refused |
| 200,000 elements made while parsing | the page is refused |
| 2 s to parse | the page is refused |
| 64 attributes on an element, 500,000 on a page | the rest are left out |
| 256 levels in the tree | deeper elements are left out |
| 256 characters in a selector | the selector is refused |

**Over:** `scraper`; regexes over the page; a full CSS engine.
**Because:** most sites that sign in with a form list in HTML and have no API. html5ever parses as browsers do, so sloppy HTML reads the same as in a browser. It is pure Rust, under MIT or Apache-2.0. `scraper` pulls in `selectors` and `cssparser`, which are MPL-2.0, and deny.toml allows that only per crate. The parser's time grows with the square of the nesting and of one tag's attributes, and the 4 MB body limit bounds neither. The script host cannot stop a host function, so the page is parsed in pieces and the limits are checked between them. Counting tags first does not work: a browser's repairs nest deeper and make more elements than the page has tags.
**Revisit if:** an adapter needs a pseudo-class (`:nth-child`) or a sibling combinator; or rcdom, a test DOM without support, stops following html5ever's releases.

## Variables, categories and searches

### A tracker fills in its adapter's variables
**Chose:** a variable is text, a choice (`choices`) or a secret (`secret`). A secret one is a key of the tracker, `tracker.<name>`. The rest are under `tracker.variables`. Every script function gets all of them as `variables`, a secret one as its marker. A list or a number is text that the script splits or reads.
**Over:** types for lists, numbers and maps; plain values beside the tracker's own keys; guessing from a name that a value is a secret.
**Because:** a plain value under `variables` cannot clash with a key that a later build gives the tracker. A secret typed there is refused, and never repeated back. Each further type is one more control and one more check, for what one line of Rhai does.
**Revisit if:** an adapter needs a value that one line cannot hold.

### What a site can say of itself is asked of the site
**Chose:** a variable marked `found` has no row on a page. The script's `capabilities_request` asks the site, and `parse` answers its values under `found`. Bowerbird asks before the first search of a day, and again after a start or a change of the tracker or its adapter, and keeps the answer in memory. A found value wins over the tracker's own, which stands in while the site does not say. `torznab` reads the ids it searches by from `t=caps` this way.
**Over:** a choice on the tracker's page; a test search with an id that is known to match; asking once, as the tracker is saved.
**Because:** a person has no way to know which ids a site searches by, and a wrong pick finds nothing and says nothing. The site's answer costs one call a day and follows a change on the site. A test search cannot tell a site without the film from one that ignores the id.
**Revisit if:** sites state ids that their search ignores.

### Category numbers of shared software are variables
**Chose:** the UNIT3D and NexusPHP adapters take each kind's category numbers as text variables, and pick by `query.kind`. Their headers have no `categories`.
**Over:** the header's `categories`; reading a site's own list first.
**Because:** a header is the same for every tracker, but each site numbers its categories as it likes. A script makes one request a page and keeps nothing between two.
**Revisit if:** an adapter can ask a site what it holds before the first page.

### Categories come from the header, handed in
**Chose:** `feed_request` gets every header category as `feed.categories`. `search_request` gets its kind's as `query.categories` (none with `every_category`), and the feed's full list as `query.site_categories`.
**Over:** the whole header map in every input; adapter functions that list the header again.
**Because:** a copy in the source drifts from the header, and the feed would then fetch categories that nothing maps. Some sites file a few films under TV, so a film asked by IMDb id needs more than its kind's categories.
**Revisit if:** an adapter needs only another kind's categories.

### Every show is searched as `show`
**Chose:** a search query's `kind` is `film` or `show`, and a header's `search` lists those two. A show tagged `daily` or `anime` says so through `air_date` or `absolute`. An adapter reads those, and `episode_tag` does it for them.
**Over:** a header field for the numberings a site can search by; kinds for daily shows and anime.
**Because:** every shipped adapter already turns `air_date` and `absolute` into words, and a site that cannot use them still finds the name.
**Revisit if:** a site answers a search by air date or absolute number with junk that costs its quota.

### An adapter names its search terms
**Chose:** `search_request` may set `terms`, the words it asks the site. They are never sent. Before each search the engine calls `IndexerProtocol::search_terms`, which asks the adapter for the same first page. It keeps the terms on the search step.
**Over:** a search that answers its terms beside its releases; showing the request's URL.
**Because:** `search_request` is pure, so a second call returns what was sent. The engine asks with `every_category` off, which holds while no adapter puts categories into its terms. A URL hides the words among categories and markers, and only the adapter knows which parameter or JSON filter holds them.
**Revisit if:** a `search_request` depends on something besides its input.

### A film not found by id is asked by name
**Chose:** when a film query with an id brings nothing, the same query goes out with no ids. It is sent only when the adapter names `terms` for it that differ from the first query's.
**Over:** a header flag that says the adapter searches by id; asking by name first; always asking both.
**Because:** only the adapter decides if ids reach the site, and equal terms mean the same request. So an adapter that ignores ids is asked once, with no new header field. The id goes first because it brings no other film of the same name.
**Revisit if:** an adapter that searches by id names no `terms`. It gets no search by name.

## Listings

### A bad listing is dropped; a page mostly bad fails
**Chose:** each listing is checked field by field, and dropped with a reason. The drops are counted in `feed_list`, `indexer_test` and `bowerbird_indexer_listings_dropped_total`. The whole page fails, and nothing from it is judged, on a misspelled field, an adapter error, or more than half its listings dropped. A feed page that is not newest first fails the poll. Each page is checked alone.
**Over:** passing whatever parses; quietly sorting a feed; checking the order across pages.
**Because:** a poll stops at the first older release, so an unsorted page would end polls early and say nothing. An adapter out of step with its site should fail loudly, not bring a little less. A check across pages failed every poll of a busy site paged by number, whose next page repeats the last listings of this one. Such a repeat is harmless: it is dropped by id.
**Revisit if:** a site truly mixes good rows with many it cannot describe.

### A listing carries only what Bowerbird uses
**Chose:** a listing has no kind, no freeleech or upload factor, no internal or scene mark, and no seeding rule (only the tracker states one). An adapter that fills an unknown field is refused, and the field is named.
**Over:** carrying a site's marks in case a rule wants them later; a kind taken from the site's category.
**Because:** nothing judges them. A category is also a poor kind: a site that files stand-up films under TV would make a film a show. The title a release is for comes from its name and ids.
**Revisit if:** a stated behavior prefers freeleech or internal releases.

### A release keeps its category as the site writes it
**Chose:** a listing's optional `category` is the site's own text for it, up to 200 characters: a code, a number or a word. The release and its `judged` step keep it, and `release_explain` shows it.
**Over:** a readable name per category in each header.
**Because:** it answers one question: which category a language verdict came from. A table of names is upkeep that no verdict reads.
**Revisit if:** a page shows the category to a person.

### A category's audio language rides on the listing
**Chose:** a listing's optional `language` is the audio language its category states. The release keeps it as `category_language`. So do a feed reject and a file placed from it. `Parser::parse_release` holds it beside the languages the name states.
**Over:** the adapter writing the language into the name; handing over the category for Bowerbird to map.
**Because:** the name is part of the release's id, and it is what a person and the download client see, so it stays the site's. A category means nothing outside its site, and only the adapter knows which ones state a language.
**Revisit if:** a site's category states more than one audio track.

### A category that says only "not English" is `not_english`
**Chose:** `not_english` is a language that only a listing's `language` sets. For a title whose own languages are all English, it is a dub. For any other title, it is the original. `engine.languages` does not offer it.
**Over:** a second field on listing and release.
**Because:** everything that reads a release's language already takes it from `category_language`, so there is one place to judge it and nothing new to store. The cost: one language that a person cannot pick.
**Revisit if:** a category names a group of languages but not which, such as "Nordic".

### An adapter names the dub its site adds to the original
**Chose:** a header's `added_dub` names a language. The release keeps it, and so does a file placed from it. A release that states that language alone also holds the original (`ReleaseLanguage::of`).
**Over:** taking an unsure language only when nothing else is found; the adapter writing `original` on each listing.
**Because:** on some sites a file named for the dub alone holds the original audio too, and the name does not say so. The file's audio tracks decide after the download. Only the parser reads the languages in a name, so the adapter cannot tell per listing.
**Revisit if:** many such downloads are refused as `wrong_language`.

## Fixtures and checks

### A fixture is a site response with what it should yield
**Chose:** `adapters/<id>/fixtures/<case>.json` holds a site response as `indexer_response` gives it. Beside it are the listings, `next` and drops, or the typed failure, that `parse` must yield. [`tests/fixtures.rs`](../../crates/bowerbird-indexers/tests/fixtures.rs) fails on an adapter with no fixture or with a different yield, and says how to add one.
**Over:** raw bodies beside expectations written by hand.
**Because:** Bowerbird has already marked the answer, so a fixture from `indexer_response` holds markers, not the tracker's values. It is quicker to read an expectation the adapter wrote than to type one.

### A real site is recorded once, by a person's choice, and scrubbed
**Chose:** a fixture is written by hand from the site's cited definition, or it comes from `indexer_response` after one call that a person chose, under the rate limit. A recorded one goes through the fixture scrubber, and its titles, names, ids and hashes are made up in the same shape. `tests/fixtures.rs` holds every fixture's hosts to the adapter's `url` and `hosts`. Tests never call a real site.
**Over:** recording in CI or in tests.
**Because:** a tracker bans an account, not a test run.

### One scrubber and one key scan for every recorded fixture
**Chose:** `SCRUB_RULES` in `bowerbird_http::testing` names, per folder of recorded fixtures, the fields kept and the fields and query parameters left `as_is`. `examples/scrub.rs` writes answers through it. A test holds every file there to what the scrubber leaves, and to no text that looks like a key: 16 or more letters and digits in a row, with at least one of each. A 40-digit hex info hash is let through.
**Over:** a scrubber and a scan per recording; checking keys by name.
**Because:** a scan written fresh each time can print the key it finds. This one says where it is and how long, never the value. A key can sit where no name gives it away: a path, a magnet's `tr=`, a cookie. `-` and `_` end a run, so an episode named `N2-O2-Ar-CO2-Ne-He-CH4` is no key. The cost: a key of short parts joined by dashes, such as a UUID, is not caught.
**Revisit if:** a source's key is short or has dashes. If a real site's id looks like a key, name it in `as_is`; never loosen what counts as one.

### A shipped adapter's fixtures come from the binary
**Chose:** the fixtures of a shipped id count for its adapter, edited or not. `adapter_fixture` holds what a person kept, and the name of each shipped one they removed, over `null`. A save that makes the adapter the shipped one again deletes those names.
**Over:** a copy of the shipped fixtures in the store; no shipped fixtures for an edited adapter.
**Because:** a copy goes stale at the next release. An edit is when a check is needed most. A site that changed its answers fails the shipped fixtures, so a person must be able to remove them to save the fix.

### `adapter_check` and the fixture tests run the same code
**Chose:** `run_recorded` runs `parse` or `login` on a site response, on the production script host. `run_request` builds what `feed_request` or `search_request` asks for, and refuses what a live call would refuse before sending. Both `adapter_check` and `tests/fixtures.rs` call it. Its hosts are the header's and the response's own. Its drops are not counted in `bowerbird_indexer_listings_dropped_total`. An adapter's error is the answer, not an `OperationError`.
**Over:** adding the `url`'s host too; counting drops under the tracker.
**Because:** a recording names the host it was made against, which may be a mirror. A test of a draft must not look on a dashboard like the site changing. An agent that repairs an adapter needs the error and its line.
**Revisit if:** a recorded test must prove a host that only the tracker's `url` allows.

### A save checks the adapter before the store's write
**Chose:** `check_save` runs the fixtures before `Config::save` takes the store's one connection. It judges the trackers as the same save leaves them. [adapters.md](../adapters.md#what-a-save-checks) says what it refuses. A tracker already on over the adapter is not checked when it is edited.

Activity reads the hosts a save added from the `values` of `config.updated`.
**Over:** running fixtures inside the save's store call; checking every tracker that is on; a stored field for added hosts.
**Because:** a fixture may run up to the script limits, and every page waits on the store's one connection. Keeping a fixture between the check and the write is the only race, and the next check sees it. A tracker already on over a failing adapter got there by a kept fixture, not by a save. Refusing its other edits would block a fix to its key while the adapter's own fix waits. The event already holds `hosts` before and after.
**Revisit if:** keeping a failing fixture should itself be refused, or a tracker on over a failing adapter should refuse every edit until it is off.

### `indexer_test` runs an unsaved tracker under its id's limits
**Chose:** an unsaved `tracker` or `adapter` runs under `indexer_id`'s rate limit, quota and sign-in hold. One whose adapter or secrets are not the saved tracker's has site sessions and link access of its own. It names only secrets under `tracker.<indexer_id>.`.

- A saved secret is used only while the call reaches no address, and over http no proxy, that its saved tracker does not reach. Otherwise the call takes the values in its own `secrets`, or answers `errors` and sends nothing.
- With no saved tracker of that id, the call's `rate_limit`, else the adapter's, stays set on the id.

**Over:** a rate limit made for each call; letting an unsaved item name any secret.
**Because:** a limit made per call would grant a new burst on every call, which breaks invariant 4. A tracker saved later under that id takes over its count. A saved secret must never go to an address the caller picked. Config refuses another item's secret, and this rule covers the tracker's own.
**Revisit if:** agents test many ids they throw away, and the leftover limits clutter `rate_limit_keys`.

### A look gets a page with no adapter
**Chose:** `indexer_test` takes `look`, a path below the tracker's `url`. It goes out as [an adapter's request does](../adapters.md#look-at-a-page-before-there-is-an-adapter), with a marker in it filled. A tracker whose `adapter` does not exist gets a stand-in with no variables, sign-in or other hosts, so it is asked as a stranger. The page is kept as an answer to `feed_request`, which `adapter_check` and `adapter_fixture_keep` take.
**Over:** a tool of its own; a full address; an adapter that throws on purpose, whose test reads as a failure.
**Because:** an agent must see a sign-in form and a list before it can write `login` and `parse`. The path is joined as `url(base, path)` joins it, so it cannot name another host.
**Revisit if:** agents need a page on another of the site's hosts before the adapter exists.

### The last site responses stay in memory, for repair
**Chose:** each adapter indexer keeps its last 4 site requests and responses, with bodies cut at 256 KB. [`indexer_response`](../adapters.md#look-at-a-page-before-there-is-an-adapter) reads them. `indexer_test` adds the fields read for each listing, and for a dropped one its reason, field and value. A page that fails names the adapter, `parse`, the field and the value. `date` hands back text it cannot read, so the listing is dropped as `bad_published_at` with that text shown.
**Over:** storing responses; `date` returning `()`, which drops the listing with no value to show.
**Because:** a repair needs what `parse` saw, and a stored copy would outlive its use. Responses are marked before anything sees them. What is kept also has every parameter with a secret-like name redacted (`passkey=`, `rsskey=`), since a page, or a request as it was written, can carry a key that Bowerbird was never given. Once an adapter or tracker names such a key, the kept answers are marked again before they are read. A key under any other name can still be there, so a fixture still goes through the scrubber.
**Revisit if:** a repair needs a response from before a restart.

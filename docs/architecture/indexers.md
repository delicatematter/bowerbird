# Adapters

This doc records what an Adapter is, what it may do, and how Bowerbird checks one. Read it before you change the Adapter contract, the header, a Listing's fields, the fixtures or the shipped Adapters. Adapters live in people's Config, out of reach of a new build. A careless change here breaks them, or lets a key reach a place it can leak from.

What a Tracker does while Bowerbird runs (sending, signing in, failing, limits, Feeds, links) is in [trackers.md](trackers.md). How a Script runs is in [plugins.md](plugins.md#scripts). The steps to add an Adapter are in [adapters.md](../adapters.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/adapter-contract-dark.svg">
  <img src="../diagrams/adapter-contract-light.svg" alt="Bowerbird hands an Adapter a Feed page or a search. The Adapter describes a Site request with markers in place of keys. Bowerbird sends it to the allowed hosts with the keys filled in, turns the keys in the answer back into markers and hands it to parse. Each Listing parse returns is checked: a good one becomes a Release, a bad one is dropped and counted. A page with more than half dropped fails whole.">
</picture>

An Adapter only converts. It turns a question into a Site request, and a Site response into Listings. Bowerbird does the rest: it sends, waits, signs in and holds the keys. So one set of limits covers every site, and an Adapter can be tested exactly on recorded answers.

## What an Adapter is

### A Tracker is read through an Adapter, and nothing else
**Chose:** a Tracker names its `adapter`. There is no choice of protocol. The `tracker` kind lives in `bowerbird-indexers`. A file that still has `protocol`, `api_key` or `categories` is refused for an unknown field.
**Over:** Torznab as a protocol of its own beside Adapters; the kind in core.
**Because:** Torznab is an Adapter too, like UNIT3D and NexusPHP. A second protocol costs a crate, fields hidden per protocol in Settings, and checks that keep each protocol's fields off the other. Core cannot name a `Secret` or a `RateLimit` without depending on settings and the HTTP client.
**Revisit if:** an Adapter cannot describe a site's answers.

### Adapters convert, Bowerbird fetches
**Chose:** an Adapter is pure functions. `feed_request(feed)` and `search_request(query)` describe a Site request. `parse(response)` returns a Listing page. Its header is data, checked when the Config item is saved. The Adapter says only if there is a `next` page. Bowerbird reads at most 10 pages a poll, and the Tracker's `pages_per_search` a search.
**Over:** an Adapter that fetches through a host function; a declarative format like Cardigann's.
**Because:** an Adapter that never sends cannot break the Rate limit, loop over a site or see a Secret. A fetch inside a Script would also escape its wall-time check ([plugins.md](plugins.md#wall-time-is-checked-between-operations)).
**Revisit if:** a site needs a conversation that a request and its answer cannot describe. A form sign-in is one, and `login` describes it one request at a time ([trackers.md](trackers.md#signing-in)).

### A shipped Adapter is for software or a protocol
**Chose:** Bowerbird ships only Adapters that many sites share.

- Its `variables` name what differs between sites, and each Tracker fills them in.
- An Adapter for one site is added as Config. Its header can hold the site's address and Rate limit, so a person types only the key or sign-in.
- The `example-*` Adapters are made up, and exist only in test builds (the `testing` feature). They hold what every shipped one is held to.

**Over:** shipping Adapters for single sites too; one Adapter with a template language in the Tracker's settings.
**Because:** what ships must be of use to everyone who installs Bowerbird, and a site's own pages change on their own schedule. The cost: each member of a site with its own software adds its Adapter. A template in settings is a second language beside Rhai, with less to check it.
**Revisit if:** another software or protocol is shared by many sites.

### A site's RSS feed is read by two Adapters, one with a search
**Chose:** the `rss` Adapter reads a site's personal RSS feed. The address after the Tracker's `url` is one Secret, `feed`. The key in it is a second one, `key`. Its `search` is empty, so the Tracker brings the newest Releases alone, and its page says Not searched. A second Adapter, `rss-search`, also searches, for NexusPHP up to 1.9.6.
**Over:** the address in a plain value with a place left for the key; learning the key from the address; one Adapter with a switch for the search; a web page Adapter for each kind of software.
**Because:** a person pastes the whole address, key and all, and a plain value would store it in plain text. A link may hold the key in its path, where only its value gives it away, so Bowerbird must know the key by itself. A header's `search` is one for every Tracker. NexusPHP turned the feed's search off in 1.9.7 and answers its newest Releases instead, so a site on it must use the first Adapter. Many programs have such a feed, and it needs no sign-in. The Adapter makes NexusPHP's download link again from the id, because the feed's own ends after an hour.
**Revisit if:** an Adapter can leave its `search` to each Tracker. Then the two are one.

### A Prowlarr's sites are ordinary Trackers
**Chose:** `prowlarr.url` and `prowlarr.api_key` connect one Prowlarr. The `prowlarr_sync` Schedule reads its list (`/api/v1/indexer`) and writes a `tracker` Config item for each enabled torrent site with films or shows. It uses the Torznab Adapter at `<address>/<number>/`. The item's `prowlarr` holds that number.

- Prowlarr sets the item's `name`, `url`, `adapter`, `variables` and `api_key`. Every other field is the person's, and a refresh keeps it.
- Each address is built from the one the person typed, never read from Prowlarr's answer. Each Tracker holds a copy of the key as its own Secret.
- A Tracker keeps its id by its number. When the address changed too, the name must match as well: numbers of another Prowlarr are other sites.
- A list that did not arrive whole changes nothing.

**Over:** one Tracker for all of Prowlarr; a kind of Tracker of its own, held in memory; Trackers that name `prowlarr.api_key`.
**Because:** as ordinary items they get priorities, limits, Feeds, Tests and history from code that exists, and nothing else has to know Prowlarr. One Tracker for all would mix sites whose seeding rules and points differ. A Config item may name only its own Secrets ([secrets.md](secrets.md#a-field-names-only-a-secret-of-its-own)), and an exception would open that rule.
**Given up:** switching a site off in Prowlarr drops the settings its Tracker had here.
**Revisit if:** people run more than one Prowlarr, or lose settings by switching sites off there.

### A shipped Adapter is placed once, then a person's own
**Chose:** a start writes each Adapter of `SHIPPED` into Config, with its fixtures, the first time it meets the id. This happens in `place_once`, before Config loads, and the id is noted in `config/adapters/.placed`. From then on it is edited, replaced and removed like one an agent added.

- A file already under that id stays as it is.
- One that was removed stays removed. Add puts it back.
- A changed one in a later version is not written over the old. `differs_from_shipped` says that they differ, and Restore Default puts the shipped one back.

**Over:** read-only definitions that the binary keeps beside Config; a copy that names its source and its hash; an update on upgrade of each one never edited.
**Because:** built in means only that setup added it. An older install gets the ones it lacks by the same rule, so its Trackers keep running. An update by itself would change how a Tracker reads its site, with no save to show for it.
**Revisit if:** sites change so often that people miss a fixed Adapter. Then say so on its row.

### Agents add Adapters through operations alone
**Chose:** an agent reads `adapter_contract`, checks with `adapter_check` on recorded answers, tests one page live with `indexer_test`, and saves an `adapter` Config item. The Adapter runs on the same host and under the same limits as a shipped one. [adapters.md](../adapters.md) walks through it with a made-up site, and a test runs every block on that page.
**Over:** shipped Adapters only; a store or folder of its own for added ones; a version field.
**Because:** a person can then use any site without waiting for a new Bowerbird. Config already has one write path, which logs its Caller. The contract only grows, so there is no version to check. The guide's site is made up, so it proves nothing about a real site, only that the page matches the operations.
**Revisit if:** a site needs what the contract lacks, such as a host function or a sign-in `login` cannot describe. Add it to the contract.

### Who saved an Adapter is read from the event log
**Chose:** `adapter_list` gives `by` and `saved_at` from the newest `config_applied` Event that wrote the Adapter.
**Over:** storing the saver in the item, or in a table of its own.
**Because:** `config_applied` already records every save with its Caller, and the item's file stays what an agent wrote. The cost: once [Retention](wants.md) prunes that Event, `by` is absent. A file edited by hand after a save still names the earlier saver.
**Revisit if:** someone needs the saver of an Adapter older than the event log.

## The contract

### The contract is served from the tables the host runs on
**Chose:** `adapter_contract` builds its answer from the tables and types the host itself uses. A test fails when a registered host function is missing from it. The guide holds one whole example Adapter, and `shipped` names the others. Asked for by id, an Adapter comes alone, without the guide and the contract. A test holds the guide and the contract together, in both forms, under 56 KiB, about 16,000 tokens.
**Over:** a contract written by hand in docs; every shipped Adapter in each answer; the guide and the contract beside each Adapter.
**Because:** agents write Adapters against it, and a second copy drifts from what the host does. The limit keeps it to what an agent reads in one call. An Adapter beside them took that room from the guide, and an agent that asks for one has often read the contract already. The cost: an agent that wants both makes two calls.
**Revisit if:** the guide and the contract alone pass the limit.

### The contract only grows
**Chose:** `crates/bowerbird-indexers/contract.json` holds the functions (when each is needed, and its input and output schemas), the signatures of host functions and failures, and the header's schema. `the_contract_only_grows` fails on anything removed or retyped. It also fails on an addition until the file is written again. Doc text, type names and `limits` are left out.
**Over:** a version for the contract; a snapshot of the whole answer.
**Because:** Adapters live in people's Config, not here. `Listing` and the header refuse unknown fields, so a removal would break a saved Adapter only when it next runs. Doc text and type names break nothing. Limits are numbers the host may tune; a lower one fails an Adapter loudly.
**Revisit if:** a change must break Adapters. Bowerbird then has to say which saved ones it breaks.

### `text: true` answers one document in place of the fields
**Chose:** with `text`, the answer is only `text`: the guide, the contract as compact JSON, then the asked Adapter's YAML, fixture names, check and Trackers. Without it, `adapter.item` is the Config item as JSON. The check runs at the call, and none is stored.
**Over:** `text` beside the fields; both forms of the Adapter in one answer; a stored last check.
**Because:** both together would be about 90 KB, past what an agent reads in one call. `settings_save` takes JSON and the UI has no YAML parser, so the item comes as JSON. A check calls no site, and fixtures change only through operations, so a fresh check is never out of date. The cost: `adapter_list` runs every Adapter's fixtures on each call.
**Revisit if:** `adapter_list` gets slow enough to notice on a page. Then keep each check with a hash of its Adapter and fixtures.

### HTML is read by a small set of selectors
**Chose:** `response.html()` gives a read-only tree, with `select`, `first`, `text` and `attr`. A selector takes tags, `*`, `.class`, `#id`, `[attr]` and `[attr=v]` (also `~=`, `^=`, `$=`, `*=`), joined by a space or `>`, and listed with `,`. html5ever parses the page into `markup5ever_rcdom`, which is copied at once into a tree that can cross threads. The limits:

| Limit | Past it |
|---|---|
| 2000 levels of nesting while parsing | the page is refused |
| 200,000 elements made while parsing | the page is refused |
| 2 s to parse | the page is refused |
| 256 levels in the tree | deeper elements are left out |
| 256 characters in a selector | the selector is refused |

**Over:** `scraper`; regexes over the page; a full CSS engine.
**Because:** most sites that sign in with a form list in HTML and have no API. html5ever parses as browsers do, so sloppy HTML reads the same as in a browser. It is pure Rust, under MIT or Apache-2.0. `scraper` pulls in `selectors` and `cssparser`, which are MPL-2.0, and deny.toml allows that only per crate. The parser's time grows with the square of the nesting and of one tag's attributes, and the 4 MB body limit bounds neither. The Script host cannot stop a host function, so the page is parsed in pieces and the limits are checked between them. Counting tags first does not work: a browser's repairs nest deeper and make more elements than the page has tags.
**Revisit if:** an Adapter needs a pseudo-class (`:nth-child`) or a sibling combinator; or rcdom, a test DOM without support, stops following html5ever's releases.

## Variables, categories and searches

### A Tracker fills in its Adapter's variables
**Chose:** a variable is text, a choice (`choices`) or a Secret (`secret`). A secret one is a key of the Tracker, `tracker.<name>`. The rest are under `tracker.variables`. Every Script function gets all of them as `variables`, a secret one as its marker. A list or a number is text that the Script splits or reads.
**Over:** types for lists, numbers and maps; plain values beside the Tracker's own keys; guessing from a name that a value is a Secret.
**Because:** a plain value under `variables` cannot clash with a key that a later build gives the Tracker. A Secret typed there is refused, and never repeated back. Each further type is one more control and one more check, for what one line of Rhai does.
**Revisit if:** an Adapter needs a value that one line cannot hold.

### What a site can say of itself is asked of the site
**Chose:** a variable marked `found` has no row on a page. The Script's `capabilities_request` asks the site, and `parse` answers its values under `found`. Bowerbird asks before the first search of a day, and again after a start or a change of the Tracker or its Adapter, and keeps the answer in memory. A found value wins over the Tracker's own, which stands in while the site does not say. `torznab` reads the ids it searches by from `t=caps` this way.
**Over:** a choice on the Tracker's page; a test search with an id that is known to match; asking once, as the Tracker is saved.
**Because:** a person has no way to know which ids a site searches by, and a wrong pick finds nothing and says nothing. The site's answer costs one call a day and follows a change on the site. A test search cannot tell a site without the film from one that ignores the id.
**Revisit if:** sites state ids that their search ignores.

### Category numbers of shared software are variables
**Chose:** the UNIT3D and NexusPHP Adapters take each Kind's category numbers as text variables, and pick by `query.kind`. Their headers have no `categories`.
**Over:** the header's `categories`; reading a site's own list first.
**Because:** a header is the same for every Tracker, but each site numbers its categories as it likes. A Script makes one request a page and keeps nothing between two.
**Revisit if:** an Adapter can ask a site what it holds before the first page.

### Categories come from the header, handed in
**Chose:** `feed_request` gets every header category as `feed.categories`. `search_request` gets its Kind's as `query.categories` (none with `every_category`), and the Feed's full list as `query.site_categories`.
**Over:** the whole header map in every input; Adapter functions that list the header again.
**Because:** a copy in the source drifts from the header, and the Feed would then fetch categories that nothing maps. Some sites file a few films under TV, so a film asked by IMDb id needs more than its Kind's categories.
**Revisit if:** an Adapter needs only another Kind's categories.

### Every show is searched as `show`
**Chose:** a Search query's `kind` is `film` or `show`, and a header's `search` lists those two. A show tagged `daily` or `anime` says so through `air_date` or `absolute`. An Adapter reads those, and `episode_tag` does it for them.
**Over:** a header field for the numberings a site can search by; Kinds for daily shows and anime.
**Because:** every shipped Adapter already turns `air_date` and `absolute` into words, and a site that cannot use them still finds the name. While `anime` was a Kind of its own, no header listed it, so no Tracker was ever asked for one.
**Revisit if:** a site answers a search by air date or Absolute number with junk that costs its quota.

### An Adapter names its Search terms
**Chose:** `search_request` may set `terms`, the words it asks the site. They are never sent. Before each search the engine calls `IndexerProtocol::search_terms`, which asks the Adapter for the same first page. It keeps the terms on the Search step.
**Over:** a search that answers its terms beside its Releases; showing the request's URL.
**Because:** `search_request` is pure, so a second call returns what was sent. The engine asks with `every_category` off, which holds while no Adapter puts categories into its terms. A URL hides the words among categories and markers, and only the Adapter knows which parameter or JSON filter holds them.
**Revisit if:** a `search_request` depends on something besides its input.

### A film not found by id is asked by name
**Chose:** when a film query with an id brings nothing, the same query goes out with no ids. It is sent only when the Adapter names `terms` for it that differ from the first query's.
**Over:** a header flag that says the Adapter searches by id; asking by name first; always asking both.
**Because:** only the Adapter decides if ids reach the site, and equal terms mean the same request. So an Adapter that ignores ids is asked once, with no new header field. The id goes first because it brings no other film of the same name.
**Revisit if:** an Adapter that searches by id names no `terms`. It gets no search by name.

## Listings

### A bad Listing is dropped; a page mostly bad fails
**Chose:** each Listing is checked field by field, and dropped with a reason. The drops are counted in `feed_list`, `indexer_test` and `bowerbird_indexer_listings_dropped_total`. The whole page fails, and nothing from it is judged, on a misspelled field, an Adapter error, or more than half its Listings dropped. A Feed page that is not newest first fails the poll. Each page is checked alone.
**Over:** passing whatever parses; quietly sorting a Feed; checking the order across pages.
**Because:** a poll stops at the first older Release, so an unsorted page would end polls early and say nothing. An Adapter out of step with its site should fail loudly, not bring a little less. A check across pages failed every poll of a busy site paged by number, whose next page repeats the last Listings of this one. Such a repeat is harmless: it is dropped by id.
**Revisit if:** a site truly mixes good rows with many it cannot describe.

### A Listing carries only what Bowerbird uses
**Chose:** a Listing has no Kind, no freeleech or upload factor, no internal or scene mark, and no seeding rule (only the Tracker states one). An Adapter that fills an unknown field is refused, and the field is named.
**Over:** carrying a site's marks in case a Rule wants them later; a Kind taken from the site's category.
**Because:** nothing judges them. A category is also a poor Kind: a site that files stand-up films under TV would make a film a show. The Title a Release is for comes from its name and ids.
**Revisit if:** a stated behavior prefers freeleech or internal releases.

### A Release keeps its category as the site writes it
**Chose:** a Listing's optional `category` is the site's own text for it, up to 200 characters: a code, a number or a word. The Release and its `judged` step keep it, and `release_explain` shows it.
**Over:** a readable name per category in each header.
**Because:** it answers one question: which category a language verdict came from. A table of names is upkeep that no verdict reads.
**Revisit if:** a page shows the category to a person.

### A category's audio language rides on the Listing
**Chose:** a Listing's optional `language` is the audio language its Category states. The Release keeps it as `category_language`. So do a Feed reject and a file placed from it. `Parser::parse_release` holds it beside the languages the name states.
**Over:** the Adapter writing the language into the name; handing over the category for Bowerbird to map.
**Because:** the name is part of the Release's id, and it is what a person and the Download client see, so it stays the site's. A category means nothing outside its site, and only the Adapter knows which ones state a language.
**Revisit if:** a site's category states more than one audio track.

### A category that says only "not English" is `not_english`
**Chose:** `not_english` is a Language that only a Listing's `language` sets. For a Title whose own languages are all English, it is a dub. For any other Title, it is the original. `engine.languages` does not offer it.
**Over:** a second field on Listing and Release.
**Because:** everything that reads a Release's language already takes it from `category_language`, so there is one place to judge it and nothing new to store. The cost: one Language that a person cannot pick.
**Revisit if:** a category names a group of languages but not which, such as "Nordic".

### An Adapter names the dub its site adds to the original
**Chose:** a header's `added_dub` names a language. The Release keeps it, and so does all that is stored from it. A Release that states that language alone also holds the original (`ReleaseLanguage::of`).
**Over:** taking an unsure language only when nothing else is found; the Adapter writing `original` on each Listing.
**Because:** on some sites a file named for the dub alone holds the original audio too, and the name does not say so. The file's audio tracks decide after the download. Only the parser reads the languages in a name, so the Adapter cannot tell per Listing.
**Revisit if:** many such downloads are refused as `wrong_language`.

### A Release's id holds the site's own id
**Chose:** `ReleaseId::with_site_id` hashes the Tracker's id, the name and, when the Listing has one, its `site_id`. Without one, or with one over 8,192 bytes, the hash is exactly `ReleaseId::of`'s. The code calls this rule C.
**Over:** Tracker and name alone; Tracker and `site_id` alone.
**Because:** every distinct torrent needs its own id. By name alone, a new upload under the same name reads as already seen. By `site_id` alone, a renamed torrent keeps its old verdict, and a reused id hides a new torrent for 14 days.
**Revisit if:** a site changes the id of the same torrent.

## Fixtures and checks

### A fixture is a Site response with what it should yield
**Chose:** `adapters/<id>/fixtures/<case>.json` holds a Site response as `indexer_response` gives it. Beside it are the Listings, `next` and drops, or the typed failure, that `parse` must yield. [`tests/fixtures.rs`](../../crates/bowerbird-indexers/tests/fixtures.rs) fails on an Adapter with no fixture or with a different yield, and says how to add one.
**Over:** raw bodies beside expectations written by hand.
**Because:** Bowerbird has already marked the answer, so a fixture from `indexer_response` holds markers, not the Tracker's values. It is quicker to read an expectation the Adapter wrote than to type one.

### A real site is recorded once, by a person's choice, and scrubbed
**Chose:** a fixture is written by hand from the site's cited definition, or it comes from `indexer_response` after one call that a person chose, under the Rate limit. A recorded one goes through the Fixture scrubber, and its titles, names, ids and hashes are made up in the same shape. `tests/fixtures.rs` holds every fixture's hosts to the Adapter's `url` and `hosts`. Tests never call a real site.
**Over:** recording in CI or in tests.
**Because:** a tracker bans an account, not a test run.

### One scrubber and one key scan for every recorded fixture
**Chose:** `SCRUB_RULES` in `bowerbird_http::testing` names, per folder of recorded fixtures, the fields kept and the fields and query parameters left `as_is`. `examples/scrub.rs` writes answers through it. A test holds every file there to what the scrubber leaves, and to no text that looks like a key: 16 or more letters and digits in a row, with at least one of each. A 40-digit hex info hash is let through.
**Over:** a scrubber and a scan per recording; checking keys by name.
**Because:** a scan written fresh each time can print the key it finds. This one says where it is and how long, never the value. A key can sit where no name gives it away: a path, a magnet's `tr=`, a cookie. `-` and `_` end a run, so an episode named `N2-O2-Ar-CO2-Ne-He-CH4` is no key. The cost: a key of short parts joined by dashes, such as a UUID, is not caught.
**Revisit if:** a source's key is short or has dashes. If a real site's id looks like a key, name it in `as_is`; never loosen what counts as one.

### `adapter_check` and the fixture tests run the same code
**Chose:** `run_recorded` runs `parse` or `login` on a Site response, on the production Script host. `run_request` builds what `feed_request` or `search_request` asks for, and refuses what a live call would refuse before sending. Both `adapter_check` and `tests/fixtures.rs` call it. Its Hosts are the header's and the response's own. Its drops are not counted in `bowerbird_indexer_listings_dropped_total`. An Adapter's error is the answer, not an `OperationError`.
**Over:** adding the `url`'s host too; counting drops under the Tracker.
**Because:** a recording names the host it was made against, which may be a mirror. A test of a draft must not look on a dashboard like the site changing. An agent that repairs an Adapter needs the error and its line.
**Revisit if:** a recorded test must prove a host that only the Tracker's `url` allows.

### A save checks the Adapter before the store's write
**Chose:** `check_save` runs the fixtures before `Config::save` takes the store's one connection. It judges the Trackers as the same save leaves them.

| The save | A header or source problem | A failing fixture |
|---|---|---|
| Changes an Adapter that a Tracker that is on uses | refused | refused |
| Changes any other Adapter | refused | saved, with its `problems` in the answer |
| Turns a Tracker on, or moves one that is on to this Adapter | refused | refused, on the Tracker's `adapter` |
| Edits a Tracker already on over it | not checked | not checked |

Activity reads the hosts a save added from the `values` of `config_applied`.
**Over:** running fixtures inside the save's store call; checking every Tracker that is on; a stored field for added hosts.
**Because:** a fixture may run up to the Script limits, and every page waits on the store's one connection. Keeping a fixture between the check and the write is the only race, and the next check sees it. A Tracker already on over a failing Adapter got there by a kept fixture, not by a save. Refusing its other edits would block a fix to its key while the Adapter's own fix waits. The Event already holds `hosts` before and after.
**Revisit if:** keeping a failing fixture should itself be refused, or a Tracker on over a failing Adapter should refuse every edit until it is off.

### `indexer_test` runs an unsaved Tracker under its id's limits
**Chose:** an unsaved `tracker` or `adapter` runs under `indexer_id`'s Rate limit, quota and Sign-in hold. One whose Adapter or Secrets are not the saved Tracker's has Site sessions and Link Access of its own. It names only Secrets under `tracker.<indexer_id>.`.

- A saved Secret is used only while the call reaches no address, and over http no proxy, that its saved Tracker does not reach. Otherwise the call takes the values in its own `secrets`, or answers `errors` and sends nothing.
- A call with Secrets is logged as `indexer_tested`, with its hosts.
- With no saved Tracker of that id, the call's `rate_limit`, else the Adapter's, stays set on the id.

**Over:** a Rate limit made for each call; letting an unsaved item name any Secret.
**Because:** a limit made per call would grant a new burst on every call, which breaks invariant 4. A Tracker saved later under that id takes over its count. A saved Secret must never go to an address the caller picked. Config refuses another item's Secret, and this rule covers the Tracker's own.
**Revisit if:** agents test many ids they throw away, and the leftover limits clutter `rate_limit_keys`.

### A look gets a page with no Adapter
**Chose:** `indexer_test` takes `look`, a path below the Tracker's `url`. It goes out as an Adapter's request does: same hosts, Rate limit, quota, size limit and sign-in, no redirect followed, a marker in it filled. A Tracker whose `adapter` does not exist gets a stand-in with no variables, sign-in or other hosts, so it is asked as a stranger. The page is kept as an answer to `feed_request`, which `adapter_check` and `adapter_fixture_keep` take.
**Over:** a tool of its own; a full address; an Adapter that throws on purpose, whose test reads as a failure.
**Because:** an agent must see a sign-in form and a list before it can write `login` and `parse`. The path is joined as `url(base, path)` joins it, so it cannot name another host.
**Revisit if:** agents need a page on another of the site's hosts before the Adapter exists.

### The last Site responses stay in memory, for repair
**Chose:** each Adapter Indexer keeps its last 4 Site requests and responses, with bodies cut at 256 KB. `indexer_response` reads them: all, one with `index`, or a part of each body with `offset` and `length`. `indexer_test` adds the fields read for each Listing, and for a dropped one its reason, field and value. A page that fails names the Adapter, `parse`, the field and the value. `date` hands back text it cannot read, so the Listing is dropped as `bad_published_at` with that text shown.
**Over:** storing responses; `date` returning `()`, which drops the Listing with no value to show.
**Because:** a repair needs what `parse` saw, and a stored copy would outlive its use. Responses are marked before anything sees them. What is kept also has every parameter with a secret-like name redacted (`passkey=`, `rsskey=`), since a page, or a request as it was written, can carry a key that Bowerbird was never given. Once an Adapter or Tracker names such a key, the kept answers are marked again before they are read. A key under any other name can still be there, so a fixture still goes through the scrubber.
**Revisit if:** a repair needs a response from before a restart.

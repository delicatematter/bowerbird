# Metadata

Everything Bowerbird knows about a film or show comes from a Metadata source: its episodes, dates, names and ids. This note says which source is asked, how hard it may be asked, and what happens to what it answers. Read it before you change a source, a date rule, a refresh or the relay client. A mistake here searches for things that are not out, breaks a source's terms or spends its Rate limit.

How a Title is found among the answers is in [matching.md](matching.md). How the project's relay is hosted is in [relay.md](relay.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/metadata-dark.svg">
  <img src="../diagrams/metadata-light.svg" alt="A search or lookup goes to the source the settings name: the relay by default, or an own key for TMDB or TheTVDB. When the relay refuses or does not answer, the own key is asked. Each source reads its File cache first, then waits for its Rate limit, then calls. An answer becomes facts in one shape and fills the Title. A refusal, or no key to fall back on, raises one metadata_unavailable Warning and the Title keeps what it has.">
</picture>

Films and shows each have a setting that names their source. Every source answers in the same shape (`TitleMetadata`), so nothing after it knows which one was asked. A source that fails never empties a Title: the stored facts stay, and one Warning says so.

## Sources

| Setting | Values | Default |
| --- | --- | --- |
| `metadata.films` | `relay`, `tmdb` | `relay` |
| `metadata.shows` | `relay`, `tvdb`, `tmdb` | `relay` |

The relay needs no key. `tmdb` needs `tmdb.api_key`. `tvdb` needs `tvdb.api_key`, and a subscriber key also needs `tvdb.pin`. `onboarding_get`'s `metadata` says when a needed key is missing.

| Field | TMDB | TheTVDB (shows) |
| --- | --- | --- |
| Key | yes | yes, and a PIN for a subscriber key |
| Ids | TMDB, IMDb, TVDB | TVDB, plus TMDB and IMDb from `remoteIds` |
| Look up by | TMDB id; IMDb or TVDB through `find` | TVDB id; TMDB or IMDb through `/search/remoteid` |
| Name | yes | the English translation not marked `isAlias`, else its own |
| Original name | yes | its own name, when an English one differs |
| Aliases | alternative titles | `aliases` and the English names marked `isAlias` |
| Poster | yes | `image` |
| Overview, genres | yes | yes; English overview where there is one; TheTVDB's genre names |
| Rating | `vote_average` | absent (`score` is popularity) |
| Keywords | yes | absent |
| Studios | production companies / networks | the original network, else the latest |
| Countries | yes | `originalCountry`, alpha-3 mapped to alpha-2 |
| Original language | yes | ISO 639-2, mapped to 639-1 |
| Show type | TMDB `type` | from genres: `Talk Show`, `News`, `Mini-Series`, `Reality`, `Documentary`; scripted is never told |
| Episodes | TMDB's numbering | the aired order (`official`), English names, absolute numbers, each episode's id |
| Episode orders | absent | every other order its seasons name that lists an episode |
| Film dates | earliest per release type, any country | n/a |
| Collection | not read | n/a |

### The project's relay is the default
**Chose:** `relay` for films and shows when the settings name nothing. An install that set a source keeps it.
**Over:** `tmdb` by default, which refuses every lookup until a person gets a key; the services the Sonarr and Radarr projects run.
**Because:** a fresh install must work with no key and with Sonarr and Radarr gone.
**Revisit if:** TMDB or TheTVDB revokes the project key, so the relay stops answering for films or shows.

### Skyhook and Radarr's metadata service are gone
**Chose:** a saved `skyhook` or `radarr_metadata` reads as `relay` and is never written back. A stored Warning about either still reads, and `Routing::close_unrouted` closes it.
**Over:** keeping them as sources without a key; rewriting saved settings; reading `skyhook` as `tvdb`, which needs a key.
**Because:** both are run by the Sonarr and Radarr projects, and no feature may depend on those. A Title filled from either holds only facts the store reads from any source.
**Revisit if:** a person needs shows with no key and no relay.

### Every source sits behind one dispatcher
**Chose:** `Sources` picks a source by Kind at each call. A field the source lacks stays absent.
**Over:** one source for both Kinds; filling a missing field from the other source.
**Because:** TheTVDB numbers episodes as most release names do. *Friends* has 236 episodes there and 228 at TMDB. A Tag or date from the wrong source misleads Decide more than a missing one.
**Revisit if:** a source needs a field that another one fills.

### A failing source raises one Warning
**Chose:** each source is wrapped in `Watched`. A refusal or an outage raises one `metadata_unavailable` Warning, and the source's next answer closes it. Not found is an answer. When the settings stop using a source, its Warning closes too (`Routing::follow`), at start and after each save.
**Because:** only an answer closes the Warning, so one about a source nobody asks would stay forever.

### A source's first call after a start is tried again
**Chose:** until one call since the start has ended, a call that finds the source unavailable is tried again after 5, 10, 20 and 40 seconds (`START_WAITS`). Later calls are tried once. These are never retried: a refusal, an answer with Retry-After, and a source that cannot be used, like one with no key.
**Over:** a time window after the start; retries on every call.
**Because:** when a host starts, the network comes up a moment after Bowerbird, and the Warning was no real fault. Later, an outage is news and the pacer asks again anyway.
**Revisit if:** a person's search is often the first call to a source that is down. It can wait 75 seconds plus each try's timeout.

### Switching sources keeps one Title
**Chose:** a Title is found by any id the two sources share, then by Kind, comparable name and year. A refresh from the new source adds its ids and reads the episodes again by season and number.
- A held Part keeps its file where its number still exists.
- A held Part the new source does not list stays. One `parts_unlisted` Warning per Title names those episodes and counts their files. It says "no longer lists" only of a Part an earlier match or refresh listed, and "does not list" of the rest.
- Answering `keep` marks those Parts, so later refreshes stop asking. A refresh that finds some listed takes them off the Warning in place, and the last one closes it.
- The Warning's `paths` are read with it, not stored, so one raised by an older build names its files too.

**Over:** a second Title per source; deleting Parts the new source lacks; matching episodes by name.
**Because:** Wants, Jobs and files hang off Title and Part ids. Episode names differ in punctuation between sources ("2000" and "2,000" in *Attack on Titan*), so only numbers can join a whole show.
**Revisit if:** a source renumbers a whole show, as with anime numbered by Absolute numbers alone.

### A file with an unlisted number is read by the other lists
**Chose:** when TheTVDB's aired order lacks a held Part's number, `other_order::episode_of` reads the number in TheTVDB's other Episode orders and, for a special, in TMDB's list. All that have it must name one listed Part, which must hold no file and be in no Job. The files move to that Part and the unlisted one goes. Anything else keeps the `parts_unlisted` Warning.
- `with_tmdb_specials` asks TMDB only for a show that holds such a special. Its list is never stored.
- TMDB's special joins TheTVDB's by a name each list has once and an air date within 30 days.
- An Episode order also needs the file name to say the episode's name.
- Absolute numbers are left out: file names write them bare.

**Over:** a numbering a person sets per show; reading a number the aired order has in another order; joining specials by the TheTVDB ids TMDB gives; trusting an order's number alone.
**Because:** a file on the wrong episode is worse than a Warning. A number the aired order has says nothing of which order the file follows. A number past a season's end can be the DVD order's or the second half of a split episode, and only the name tells them apart. TMDB's TheTVDB ids for episodes point at entries TheTVDB has since replaced (*The Thick of It*, 2005).
**Revisit if:** many files keep the Warning though their order is clear.

## Calls, keys and limits

### One HTTP client for every source
**Chose:** `bowerbird_http::MetadataClient` holds what all sources share: the File cache (24 hours, keyed by the URL without the key), the Rate limit, the count of requests sent, and errors that name the source. A source keeps only its address, its key (`SourceKey`) and its parsing.
**Over:** a copy per source, which had drifted apart; a trait per source.
**Because:** the sources differ only in their key, and a key is data. Leaving it out of the cache key keeps a Secret out of file names.
**Revisit if:** a source needs more than a GET that answers JSON.

### One Rate limit per source, and a 5xx pauses it
**Chose:** each source calls under `RateLimitKey::Metadata(name)`. One metric counts waits, labeled by `source`. A 5xx pauses the source as a 429 does: for its Retry-After, else a minute.
**Over:** treating a 5xx as a plain error, so the next call goes at once.
**Because:** a source that fails with a 5xx is rarely back a second later, and asking again adds load.
**Revisit if:** TMDB's 5xx turn out to be single failures that a retry would fix.

### Adopted Titles, Wants with an id and background refreshes have their own budget, counted in requests
**Chose:** matching Titles a scan adopted, and Wants whose Title came with an id, and the refreshes of `metadata_refresh` spend a budget of their own: 100 requests a minute, 10 at once, and never more than the lowest Rate limit of the chosen sources. It counts the requests each really sent (`MetadataSource::requests_sent`). Its own worker loop runs every second: Wants first, then adopted Titles, then one refresh at most. Wants known by name alone keep the slower pacer, one a minute.
**Over:** sharing the match pacer, which takes hours for a library of hundreds; one budget per Title; an estimate of TMDB's request count, which charges other sources for calls they never make.
**Because:** an import brings a whole library as Wants, and what is missing of it is known only once each is matched: one a minute takes hours. A TMDB show costs one request plus one per 20 seasons, and a cached answer costs nothing. TMDB's own limit is 120 a minute, so a sixth stays free and a Want by name never waits behind a library. The relay's served pace is 120 a minute too, and one lookup there is one request. So a refresh a second, 60 a minute, fits below the budget through the relay, and with an own TheTVDB key the budget slows it. Requests others send during a match count too, which errs on the safe side.
**Revisit if:** Wants by name wait on their match during a first import.

### Saved settings apply at the next call
**Chose:** every source is built at start, and the settings are read at each call. A call in flight finishes on its source. A changed `tmdb.rate_limit` changes the limit in place: calls already made still count, today's quota included, and a waiting call keeps its turn.
**Over:** a new limiter on each change.
**Because:** a new one grants a full burst and a fresh day on every save. An agent that saves often would add up to bursts at TMDB.
**Revisit if:** a lowered limit must also hold back calls already waiting.

### `tmdb.api_key` takes either kind of TMDB key
**Chose:** a key shaped like a JWT (three base64url parts split by dots) is a v4 read access token, sent as `Authorization: Bearer`. Anything else goes as the v3 `api_key` query parameter.
**Over:** a second setting for the token.
**Because:** the two shapes never overlap, and a person pastes whichever TMDB's account page shows.
**Revisit if:** TMDB issues a third shape.

### TheTVDB's token lives in memory and is renewed on a refusal
**Chose:** one sign-in (`POST /login`) gives a token, kept with the key and PIN it came from. A changed key or PIN signs in again. A call refused with 401 or 403 signs in again and asks once more. A refused sign-in is the source's refusal.
**Over:** a sign-in per call; a timer from the token's lifetime of a month.
**Because:** a refusal is the one sure sign that the token ran out. A sign-in counts against the Rate limit like any call.
**Revisit if:** TheTVDB refuses tokens for reasons a new one does not fix.

## The relay as a source

### `relay` has one client and one address
**Chose:** `Relay` asks the one address in `metadata.relay_url` through `RelayFormat`, with no key and no sign-in. The default address is `PROJECT_RELAY`.
- When the relay refuses or does not answer, the own key for that Kind is asked if it is set: TMDB for films, TheTVDB for shows. With no key, the refusal stands.
- The address has its own Rate limit and one `relay` File cache. A failed connection pauses nothing.
- An empty address makes `relay` unusable, like TMDB without a key.

**Over:** a list of addresses tried in order; the project's relay as a fallback behind an own one; TMDB as the fallback for shows; refusing to save an empty address.
**Because:** a person either uses the default relay, runs their own, or goes direct with their own keys. One address covers all three. TheTVDB as the fallback keeps the episode numbers the relay gave.
**Revisit if:** a relay that hangs makes every lookup wait for its timeout.

### A relay is asked only in its own format
**Chose:** `RelayFormat` asks for every search, film, show, TheTVDB slug and TMDB list of a show's specials. A path `/about` does not list is refused with no call, and the own key answers if set. An answer that does not decode is `unavailable` and never cached.
**Over:** the TMDB and TheTVDB clients pointed at the relay; a version check that picks the paths.
**Because:** the relay reads each source once for everyone, and a show's several calls become one. A relay without TheTVDB still serves films.
**Revisit if:** old relays must be supported.

### `/about` is kept in the File cache; its pace in memory
**Chose:** `/about` is fetched outside the Rate limit and kept in the File cache. When the relay does not answer, the kept copy holds. The day's count and a "too old" refusal (426) stay in memory.
**Over:** a store table; fetching the document under the Rate limit.
**Because:** a spent day must not hide a new `min_version`. The relay does not enforce its pace, so a restart that grants a fresh day costs it nothing it refuses.
**Revisit if:** the relay enforces `per_day`.

### A relayed answer starts Bowerbird's own clock
**Chose:** a Title's age counts from the moment Bowerbird fetched it, from the relay as from a source. The relay does not say how old its row is. A row the relay has kept for 170 days still gives Bowerbird its full period.
**Over:** counting from the day the relay asked the source.
**Because:** the relay and Bowerbird are two caches with a timer each. The relay ends a row early when a source says the Title changed ([relay.md](relay.md#change-feeds-end-a-stored-answer-early)).
**Revisit if:** a source's terms count both together.

### A relay's own refusal is told by its body
**Chose:** a 4xx whose whole body is `{"error": "<reason>"}` is the relay refusing (`forbidden`), so the own key is asked. The relay's own 404 `not_found` means the Title does not exist there. Any other 4xx body came from the upstream.
**Over:** a marker header; remembering which upstream an address lacks.
**Because:** neither TMDB nor TheTVDB answers an error with that one field alone. A refusal costs the relay no upstream call, and its config can change, so a refused path is asked again each time.
**Revisit if:** an upstream answers a lone `error` field.

### An edge's page stops calls for 5 to 60 minutes; a busy relay pauses one kind of call
**Chose:** what a relay address answers decides how long it is left alone.

| Answer | Then |
| --- | --- |
| 403, 404 or 5xx with a body that is not JSON, or none | It came from an edge in front of the relay. The address, `/about` included, is not asked for 5 minutes. Each further page in a row adds 5 minutes, up to 60. An answer from the relay itself starts the count again, and so does a restart. The page is never shown. |
| 503 with Retry-After | Only searches, or only lookups, wait, at most 5 minutes. |
| Any other 5xx | The address pauses, as any source does. |

Query parameters go to the relay sorted by name, because its edge caches by the literal URL.
**Over:** a Warning kind of its own; pausing the whole address for every 503; a stop of a day after one page.
**Because:** an edge that blocked one call blocks the next, and the relay cannot speak through it. A relay that restarts behind its own proxy also gives such a page (a bare 502). That is over in minutes, so the first stop is short. The relay budgets searches apart, so lookups can go on.
**Revisit if:** an edge answers JSON, or one call an hour is too many for an edge that keeps blocking.

### Every relay call names the version and a random install id
**Chose:** `bowerbird-version` and `bowerbird-install` headers go on every call to a relay, `/about` included, and never on a direct call. The id is 16 random bytes in hex, made at the first start and kept in `install_id` in the state folder. Settings > Metadata shows it.
**Over:** a signed id with enrollment; the id in `User-Agent`; making the id at the first relay call.
**Because:** the relay only counts installs, so nothing needs a signature. An edge keeps a copy per `User-Agent`, so an id there would give every install its own copies. The first relay call is async, where a file write would block; the start is not.
**Revisit if:** the relay ever paces or refuses by the id.

### One Relay switch covers both sources
**Chose:** Settings > Metadata shows one switch over `metadata.films` and `metadata.shows`. It is on when either is `relay`. Turning it on sets both to `relay`. Turning it off sets films to `tmdb` and shows to `tvdb`, and shows their key boxes. The page counts the pair as one change. `install_rotate` makes a new install id that every clone of `InstallId` reads at once.
**Over:** a stored `relay` flag; a rotate that waits for a restart.
**Because:** a flag would say what the two settings already say. Waiting for a restart would send the old id on the next calls.
**Revisit if:** a person needs a mixed pair of sources from the page.

### One crate asks and reads each upstream and holds the relay's format
**Chose:** `bowerbird-upstream` writes each request to TMDB and TheTVDB, maps TMDB's and TheTVDB's JSON to `TitleMetadata`, and holds the relay's format: that type's own JSON, or a list of `SearchRow` for a search, gzipped. A direct search builds the same rows. An unknown field, show status, show type or episode order is skipped. An unknown Kind is refused.
**Over:** protobuf; a second copy of `TitleMetadata` for the wire; every field of a search result.
**Because:** gzip takes back most of what protobuf saves, and JSON needs no schema or build step. A search row holds what the search bar, the folder-name matcher and the ranking read; the lookup brings the rest. Skipping unknown words lets an older install read a newer relay.
**Revisit if:** a long show's answer grows too large for one request, or a page needs another field in a search row.

### The model types live in the crate the relay links
**Chose:** `bowerbird_upstream::metadata_types` holds `TitleMetadata`, `Kind`, `ExternalIds`, `Language`, the name helpers and `text_enum!`. `bowerbird-core` re-exports each at its old path. `bowerbird-upstream` never depends on core. `JsonSchema` sits behind its `schemars` feature.
**Over:** a core feature that drops its runtime half; a copy of the types in the relay.
**Because:** the relay links 20 crates this way instead of 95. Core's runtime parts run through most of its modules, so a feature would gate half the crate.
**Revisit if:** the mapping needs a type that holds an internal id, a Tag or anything else of core's.

## Dates: when a Part is out

A Part is searched only once it is out. These rules decide the first day (`part::out_day`).

| Part | Out from |
| --- | --- |
| Film with dates | its earliest cinema, digital or physical date |
| Film with no date | 1 January after its year |
| Film with no date and no year | never; it stays `unreleased` |
| Episode with an air date | the next day, in UTC |
| Episode with no date | when a later episode of its season is out; never for a special |

### A film's dates are the earliest in any country
**Chose:** cinema is TMDB's earliest theatrical date (types 3 and 2), else its primary release date. Digital is the earliest type 4, physical the earliest type 5. Premieres (1) and TV (6) do not count.
**Over:** the dates of one chosen region.
**Because:** Trackers are global: a digital release in one country puts WEB Releases everywhere. A premiere is a festival screening and produces no Release.
**Revisit if:** Profiles need to wait for a local release, such as one with dubbed audio.

### A film is out at its earliest date
**Chose:** the first of its cinema, digital and physical dates.
**Over:** waiting 90 days after a lone cinema date; counting a Release seen on a Tracker as out.
**Because:** a wait kept films back while WEB Releases already existed. The cost is searching for films that have only cams, or whose only date is a premiere. Each is searched once, then left to the Feeds.
**Revisit if:** films in cinemas make up much of a staggered search.

### A film with no date is out once its year ends
**Chose:** the year is read from the Title each time, never stored in the Part's dates.
**Over:** leaving the film `unreleased` until a source dates it.
**Because:** a source may give an old film only its year, and such a film was never searched.
**Revisit if:** films with a past year and no date are often not out yet.

### An episode is out the day after its air date
**Chose:** the start of the next UTC day.
**Over:** the start of the air date itself.
**Because:** a source gives the broadcaster's local day with no time, and most broadcasts are in the evening. The day's start searched hours before anything existed. The end of the day is still early for an evening in the Americas; the Feed brings those Releases when they appear.
**Revisit if:** a source gives an air time.

### An undated episode is out with the next one of its season
**Chose:** the neighbors are read each time. The stored dates stay the source's.
**Over:** writing the neighbor's date onto the Part, which would look like the source's and outlive a correction; leaving the episode `unreleased`.
**Because:** sources leave dates off episodes that aired long ago. Such an episode was never searched, and it blocked its season's pack. Specials are left out because season 0 is not numbered in airing order.
**Revisit if:** a source lists an undated episode, not yet aired, ahead of aired ones.

## Episodes, numbers and orders

### Shows from TMDB keep TMDB's numbers
**Chose:** one Part per TMDB episode, by season and number. Specials are season 0. Seasons are appended to the show's request, at most 20 a request.
**Over:** one request per season.
**Because:** a show of 30 seasons takes three requests.
**Revisit if:** a show's Releases stop matching its Parts.

### A source's Absolute numbers replace the count, whole
**Chose:** `AbsoluteNumbers` uses the source's numbers when any Part of the Title has one. It counts across seasons only when none has. A refresh clears the number on every Part the source does not number.
**Over:** always counting; filling gaps in a source's numbers with the count.
**Because:** specials and split seasons shift a count, and release names follow TheTVDB's numbers. Mixing the two could give two Parts the same number.
**Revisit if:** a source numbers only some regular episodes, so the rest cannot be found by number.

### Episode orders live on the Title's row, not on `Title`
**Chose:** a show's other orders (`dvd`, `absolute`, `alternate`, `regional` and the API's `altdvd` and `alttwo`) are kept on its stored row, each episode by Episode id. `title_read` serves them. Only orders the show's seasons name are read, one call per 500 episodes. A match or refresh replaces them. A source that gives none keeps the last. A rematch clears them ([choosing.md](choosing.md#readings)). Each Part keeps its Episode id until the source stops giving one.
**Over:** a field on `Title`; a table; a column per order on each Part.
**Because:** every Event that holds a Title would copy a long show's orders whole. A table needs a row in the kept-state fixture and its own delete.
**Revisit if:** reading the row for search or matching gets slow.

## What a source's facts become

### Aliases are names in Latin script only
**Chose:** a Title's aliases are its original and alternative titles in Latin script, one per spelling that matching tells apart.
**Over:** every alternative title.
**Because:** TMDB lists dozens per film, mostly other scripts and case variants. Release names use Latin script, so the rest never match and only make every answer bigger.
**Revisit if:** Trackers whose release names use another script are added.

### A show's type is Tags, nothing more
**Chose:** TMDB's `type` becomes a Show type, which the built-in Tag rules read. They tag a talk or news show `daily`, and a show whose genre or keyword says Anime `anime`.
**Over:** only suggesting the two when a person adds a show; a miniseries without season folders.
**Because:** a rule reaches the shows already in the Library, and a person can see it, take the Tag off or turn the rules off.
**Revisit if:** shows a source calls Anime but releases as `S01E01` are found less often with the Tag.

### TheTVDB's genres are taken as given
**Chose:** its genre names become genre Tags unmapped.
**Over:** mapping them onto TMDB's names, which would be guesswork to keep up.
**Revisit if:** the Media path choice must work the same across sources.

## Refreshes

### A refresh adds and redates, never changes a state
**Chose:** `refresh_title` adds Parts it has not seen as `Announced::Later`, so the Want's Scope decides if they are wanted. It rewrites the dates of known Parts. It leaves their states, and any Part the source dropped, alone.
**Over:** working out states again from the new dates; deleting dropped episodes.
**Because:** a known Part may be in the middle of a Job or in the Library. A dropped episode may still have a file. `mark_out` already moves a Part on once its date passes.
**Revisit if:** postponed episodes stay `missing` long enough to waste searches.

### An answer with no episodes is a failed refresh
**Chose:** `refresh_title` refuses an answer that lists no Parts when the last answer listed any, and changes nothing. If the last answer listed none either, the empty answer is taken.
**Over:** taking it, which marks every episode `dropped`; refusing whenever any Part has a number.
**Because:** one empty answer would finish an ended show's Want and stop the search for its missing episodes. A source with a bad day is far more common than one that lost a show. Where the source never listed the episodes a scan found, refusing would leave the Title Expired forever.
**Revisit if:** a source lists episodes on another call, so an empty list is normal.

### A refresh takes a new name and keeps the old one as an alias
**Chose:** the Title takes the source's name, and the old name joins its aliases. A refresh only adds aliases. A match replaces them, so a wrong match leaves none behind. The folder on disk keeps its name, and new files go where the Title's files already are. Searches use the current name only.
**Over:** a list of former names; renaming the folder; a second search under the old name.
**Because:** uploads keep the old name for a while, and matching already reads aliases. Moving a folder risks the Library for looks. A second search doubles the Tracker calls of every renamed show.
**Revisit if:** an alias the source dropped matches another show's uploads.

### A refresh of one Title goes past the File cache
**Chose:** `title_refresh` with a `title_id` asks the source itself. Without one, the File cache may answer. The worker goes past the cache only for a feed Release the show does not list.
**Over:** every refresh past the cache; a `fresh` input.
**Because:** a person refreshes one Title because the source has news, and the cache may hold yesterday's answer. For every show, that would spend the Rate limit on answers that rarely changed.
**Revisit if:** a page refreshes a Title without a click.

### A refresh of every show is a Task per show
**Chose:** `title_refresh` with no `title_id` queues one `title.refresh` Task per show, skips a show whose Task already waits, and answers how many it queued. An old `shows_refreshed` Event still reads; nothing logs a new one.
**Over:** one background loop that ends in one Event.
**Because:** a Task is counted in the bar, resumes after a restart and keeps its own failure. The Schedule's refresh covers only shows that are due and may run beside the Tasks, so a show can be looked up twice.
**Revisit if:** a caller needs to know which Parts each show gained.

### Every filled Title is looked up again by its release date
**Chose:** one Schedule, `metadata_refresh`, hourly. A run queues each filled Title whose stored facts are too old:

| The Title | Its facts are good for |
|---|---|
| a show that still airs: its status is not ended | 1 day |
| a film released under a month ago, not released yet, or undated | 7 days |
| a film released at least a month ago, or a show that has ended | 30 days |
| a film released, or a show ended, at least 5 years ago | 180 days |

- An ended show counts from its last air date, a film from its earliest date (`pacing::refresh_age`).
- The age counts from `metadata_at`, which every match and every successful lookup set, whoever answered: the source, the relay or the File cache.
- Each is a background `title.refresh` Task ([tasks.md](tasks.md#a-background-task-is-a-run-apart-that-no-page-shows)). `Engine::work_background_at` runs one a second at most, on [the budget first matches have](#adopted-titles-wants-with-an-id-and-background-refreshes-have-their-own-budget-counted-in-requests). The shortest-lived facts go first.
- A failed lookup keeps the stored facts. Its Task is queued again with a later `not_before`. When the source does not know the Title (`not_found`), that is a day on, then longer, up to a week. Any other failure is a fault that ends by itself: 5 minutes on, 5 more for each in a row, an hour at most (`pacing::fault_wait`), and past the File cache, which may hold a show's answer with no episodes. `task::Failures` counts the two apart.
- A lookup the source never answered for (`OperationError::held_back`) is not a failed one, through the relay or with an own key: a call not sent, such as during a pause or with the quota spent, a wait the source asked for, or an edge's page. The Task's `not_before` is when the error's Retry-After ends, or an hour on when there is none. The source's own error counts as failed, though a 5xx pauses the source: without a growing wait, one Title it cannot answer would pause it for all again and again. So does the relay's own error when the own key was held back.
- A removed film is looked up at 180 days, with no Event and no new id, so it never merges with a Title of the Library.
- No Warning says that facts are old.
- [A feed Release for an unlisted episode](searching.md#a-feed-release-for-an-unlisted-episode-looks-its-show-up-again) still looks its show up at once.

**Over:** every Title at one age, five months, with a Warning past six; a second rule for wanted shows and films not out yet; asking as rarely as the relay does; a day's wait for every lookup that got no metadata, which held a Title back long after the relay was asked again.
**Because:** a show that airs changes daily, and an old film hardly ever. The relay keeps its own cache with its own clock, so it is what spares the sources, and Bowerbird can ask often enough that its own facts are not stale. The budget bounds a run whatever is due: a 5,000-Title library whose facts are all too old after an upgrade takes at least 1.4 hours through the relay. With 300 shows that air, 100 films new or to come, 1,600 Titles under 5 years and 3,000 older, it then sends about 16 an hour.
**Revisit if:** a source's limit falls below 60 calls a minute.

### Text that nothing refreshes is dropped
**Chose:** the text a source describes a Title with (`title::DESCRIBED`) goes once a Title is `METADATA_LIMIT` past its last refresh, or `METADATA_UNREFRESHED_LIMIT` for a removed show, which nothing refreshes. A show in the Library keeps its status and Episode orders. A new Event never stores the text. Retention removes it from Events older than `METADATA_UNREFRESHED_LIMIT`, by deleting each such Event and inserting it again with its id and `seq`. A Title keeps `metadata_at`, so asking for a removed one again refreshes it at the next run. `METADATA_LIMIT` is 181 days, the shortest six months: the oldest facts are due at 180, which leaves a day of runs to renew them.
**Over:** deleting those Events, which loses an open Want's history; dropping the text when the Title is removed; clearing `metadata_at`, after which nothing would refill a canceled Want's Title.
**Because:** Activity names a Title by name and year, and the rest serves no history. A show's status and orders decide whether its Want is done and which episodes a pack holds, so dropping them would change what is downloaded. The log refuses updates and the store is frozen, so delete and insert is the only way.
**Revisit if:** something that reads Events needs one of those fields.

### Run now of `metadata_refresh` looks up every filled Title once
**Chose:** a `schedule_run` of `metadata_refresh` queues a Task for every filled Title in the Library, whatever its age, and starts the ones put off. The File cache answers as for a run on time.
**Over:** a second Schedule; going past the File cache, which Settings > Metadata can empty instead.
**Because:** a fact a newer build stores, such as a rating, would take up to 180 days to reach an old film. Run now brings it in minutes.

## Code and tests

### The metadata operations live in their own area crate
**Chose:** `metadata_search`, `metadata_lookup` and `title_refresh` sit in `bowerbird-metadata`, over `Arc<dyn MetadataSource>`. Each source only implements the trait.
**Over:** keeping them in the TMDB client; folding them into the engine.
**Because:** they touch the store and the Media path choice, and each source would have copied them.
**Revisit if:** a source needs an operation the others cannot answer.

### Tests run on made-up answers in the source's format
**Chose:** no answer from a source is kept in the repository. `tests/format.rs` in `bowerbird-upstream` builds an answer and tries every field missing, `null`, empty and of another type. The fixtures beside `bowerbird-metadata`'s tests hold one small made-up show or film per shape the client and the matching handle. `tests/tmdb_live.rs`, run by hand, checks that TMDB still answers in that format.
**Over:** recorded answers, which were licensed data in bulk; recorded answers with the text replaced, which still held the source's dates and ids; a property-test library, as the fields and the values to try are few enough to try them all.
**Because:** the format is what the code depends on, and it is not the source's content. The cost: an oddity of a real answer that nobody thought of shows up only in use.
**Revisit if:** a real answer breaks the reading. Add its shape to the format tests, with made-up values.

### TMDB's terms
[TMDB's terms](https://www.themoviedb.org/api-terms-of-use) ask for three things that bind the code. The application shows TMDB's logo and a "not endorsed or certified by TMDB" notice; [ui.md](ui.md) says how the UI does it. Content is cached for at most six months. Handing cached data on as a data set for AI training counts as commercial use.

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

### The project's relay is the default ([#2590](https://github.com/delicatematter/bowerbird/issues/2590))
**Chose:** `relay` for films and shows when the settings name nothing. An install that set a source keeps it.
**Over:** `tmdb` by default, which refuses every lookup until a person gets a key ([#866](https://github.com/delicatematter/bowerbird/issues/866)); the services the Sonarr and Radarr projects run.
**Because:** a fresh install must work with no key and with Sonarr and Radarr gone.
**Revisit if:** TMDB or TheTVDB revokes the project key, so the relay stops answering for films or shows.

### Skyhook and Radarr's metadata service are gone ([#3027](https://github.com/delicatematter/bowerbird/issues/3027))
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
**Because:** when a host starts, the network comes up a moment after Bowerbird, and the Warning was no real fault ([#1739](https://github.com/delicatematter/bowerbird/issues/1739)). Later, an outage is news and the pacer asks again anyway.
**Revisit if:** a person's search is often the first call to a source that is down. It can wait 75 seconds plus each try's timeout.

### Switching sources keeps one Title
**Chose:** a Title is found by any id the two sources share, then by Kind, comparable name and year. A refresh from the new source adds its ids and reads the episodes again by season and number.
- A held Part keeps its file where its number still exists.
- A held Part the new source does not list stays. One `parts_unlisted` Warning per Title names those episodes and counts their files. It says "no longer lists" only of a Part an earlier match or refresh listed, and "does not list" of the rest.
- Answering `keep` marks those Parts, so later refreshes stop asking.

**Over:** a second Title per source; deleting Parts the new source lacks; matching episodes by name.
**Because:** Wants, Jobs and files hang off Title and Part ids. Episode names differ in punctuation between sources ("2000" and "2,000" in *Attack on Titan*), so only numbers can join them.
**Revisit if:** a source renumbers a whole show, as with anime numbered by Absolute numbers alone.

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

### Adopted Titles have their own budget, counted in requests
**Chose:** matching Titles a scan adopted spends a budget of its own: 100 requests a minute, 10 at once, and never more than the lowest Rate limit of the chosen sources. It counts the requests each match really sent (`MetadataSource::requests_sent`). Its own worker loop runs every second. Wants and show refreshes keep the slower pacer, one a minute, and go first.
**Over:** sharing the match pacer, which takes hours for a library of hundreds; one budget per Title; an estimate of TMDB's request count, which charges other sources for calls they never make.
**Because:** a TMDB show costs one request plus one per 20 seasons, and a cached answer costs nothing. TMDB's own limit is 120 a minute, so a sixth stays free and a Want never waits behind a library. Requests others send during a match count too, which errs on the safe side.
**Revisit if:** Wants wait on their match during a first import.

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

### `relay` reuses the TMDB and TheTVDB clients ([#2133](https://github.com/delicatematter/bowerbird/issues/2133), [#2502](https://github.com/delicatematter/bowerbird/issues/2502))
**Chose:** `Relay` holds a TMDB and a TheTVDB client pointed at the one address in `metadata.relay_url`, with no key and no sign-in. The default address is `PROJECT_RELAY`.
- When the relay refuses or does not answer, the own key for that Kind is asked if it is set: TMDB for films, TheTVDB for shows. With no key, the refusal stands.
- The address has its own Rate limit and one `relay` File cache. A failed connection pauses nothing.
- An empty address makes `relay` unusable, like TMDB without a key.

**Over:** a list of addresses tried in order; the project's relay as a fallback behind an own one; TMDB as the fallback for shows; refusing to save an empty address.
**Because:** a person either uses the default relay, runs their own, or goes direct with their own keys. One address covers all three. TheTVDB as the fallback keeps the episode numbers the relay gave.
**Revisit if:** a relay that hangs makes every lookup wait for its timeout.

### The relay's own paths are asked where its `/about` lists them ([#2303](https://github.com/delicatematter/bowerbird/issues/2303))
**Chose:** `RelayFormat` asks the relay's own paths for films when `/about` lists every one of them for films, and likewise for shows. Otherwise the pass-through clients ask. An id no own path takes, and a TheTVDB slug, always pass through. An answer that does not decode is `unavailable` and never cached.
**Over:** a setting or a version check that picks the format; one switch for both Kinds.
**Because:** the document says what the relay serves now, and it can change. A relay without TheTVDB still serves films its own way. An own path turns a show's several calls into one.
**Revisit if:** the relay drops the pass-through paths, or serves slugs itself.

### `/about` is kept in the File cache; its pace in memory ([#2272](https://github.com/delicatematter/bowerbird/issues/2272))
**Chose:** `/about` is fetched outside the Rate limit and kept in the File cache. When the relay does not answer, the kept copy holds. The day's count and a "too old" refusal (426) stay in memory.
**Over:** a store table; fetching the document under the Rate limit.
**Because:** a spent day must not hide a new `min_version`. The relay does not enforce its pace, so a restart that grants a fresh day costs it nothing it refuses.
**Revisit if:** the relay enforces `per_day`.

### A relay's own refusal is told by its body ([#2152](https://github.com/delicatematter/bowerbird/issues/2152))
**Chose:** a 4xx whose whole body is `{"error": "<reason>"}` is the relay refusing (`forbidden`), so the own key is asked. The relay's own 404 `not_found` means the Title does not exist there. Any other 4xx body came from the upstream.
**Over:** a marker header; remembering which upstream an address lacks.
**Because:** neither TMDB nor TheTVDB answers an error with that one field alone. A refusal costs the relay no upstream call, and its config can change, so a refused path is asked again each time.
**Revisit if:** an upstream answers a lone `error` field.

### An edge's page stops calls for a day; a busy relay pauses one kind of call ([#2280](https://github.com/delicatematter/bowerbird/issues/2280))
**Chose:** what a relay address answers decides how long it is left alone.

| Answer | Then |
| --- | --- |
| 403 or 5xx with a body that is not JSON, or none | It came from an edge in front of the relay. The address, `/about` included, is not asked for a day. The page is never shown. |
| 503 with Retry-After | Only searches, or only lookups, wait, at most 5 minutes. |
| Any other 5xx | The address pauses, as any source does. |

Query parameters go to the relay sorted by name, because its edge caches by the literal URL.
**Over:** a Warning kind of its own; pausing the whole address for every 503.
**Because:** an edge that blocked one call blocks the next, and the relay cannot speak through it. The relay budgets searches apart, so lookups can go on.
**Revisit if:** an edge answers JSON, or a relay restarting behind its own proxy (a bare 502) costs installs a day of metadata.

### Every relay call names the version and a random install id ([#2567](https://github.com/delicatematter/bowerbird/issues/2567))
**Chose:** `bowerbird-version` and `bowerbird-install` headers go on every call to a relay, `/about` included, and never on a direct call. The id is 16 random bytes in hex, made at the first start and kept in `install_id` in the state folder. Settings > Metadata shows it.
**Over:** a signed id with enrollment ([#2134](https://github.com/delicatematter/bowerbird/issues/2134)); the id in `User-Agent`; making the id at the first relay call.
**Because:** the relay only counts installs, so nothing needs a signature. An edge keeps a copy per `User-Agent`, so an id there would give every install its own copies. The first relay call is async, where a file write would block; the start is not.
**Revisit if:** the relay ever paces or refuses by the id.

### One Relay switch covers both sources ([#2661](https://github.com/delicatematter/bowerbird/issues/2661))
**Chose:** Settings > Metadata shows one switch over `metadata.films` and `metadata.shows`. It is on when either is `relay`. Turning it on sets both to `relay`. Turning it off sets films to `tmdb` and shows to `tvdb`, and shows their key boxes. The page counts the pair as one change. `install_rotate` makes a new install id that every clone of `InstallId` reads at once.
**Over:** a stored `relay` flag; a rotate that waits for a restart.
**Because:** a flag would say what the two settings already say. Waiting for a restart would send the old id on the next calls.
**Revisit if:** a person needs a mixed pair of sources from the page.

### One crate reads each upstream and holds the relay's format ([#2275](https://github.com/delicatematter/bowerbird/issues/2275), [#2517](https://github.com/delicatematter/bowerbird/issues/2517))
**Chose:** `bowerbird-upstream` maps TMDB's and TheTVDB's JSON to `TitleMetadata`, and holds the relay's format: that type's own JSON, or a list of `SearchRow` for a search, gzipped. A direct search builds the same rows. An unknown field, show status, show type or episode order is skipped. An unknown Kind is refused.
**Over:** protobuf; a second copy of `TitleMetadata` for the wire; every field of a search result.
**Because:** gzip takes back most of what protobuf saves, and JSON needs no schema or build step. A search row holds what the search bar, the folder-name matcher and the ranking read; the lookup brings the rest. Skipping unknown words lets an older install read a newer relay.
**Revisit if:** a long show's answer grows too large for one request, or a page needs another field in a search row.

### The model types live in the crate the relay links ([#2301](https://github.com/delicatematter/bowerbird/issues/2301))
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

### A film is out at its earliest date ([#2516](https://github.com/delicatematter/bowerbird/issues/2516))
**Chose:** the first of its cinema, digital and physical dates.
**Over:** waiting 90 days after a lone cinema date; counting a Release seen on a Tracker as out ([#2366](https://github.com/delicatematter/bowerbird/issues/2366)).
**Because:** a wait kept films back while WEB Releases already existed. The cost is searching for films that have only cams, or whose only date is a premiere. The backlog search's minimum interval, a day by default, bounds it.
**Revisit if:** the backlog search spends much of its day on films in cinemas.

### A film with no date is out once its year ends ([#2360](https://github.com/delicatematter/bowerbird/issues/2360))
**Chose:** the year is read from the Title each time, never stored in the Part's dates.
**Over:** leaving the film `unreleased` until a source dates it.
**Because:** a source may give an old film only its year, and such a film was never searched.
**Revisit if:** films with a past year and no date are often not out yet.

### An episode is out the day after its air date
**Chose:** the start of the next UTC day.
**Over:** the start of the air date itself.
**Because:** a source gives the broadcaster's local day with no time, and most broadcasts are in the evening. The day's start searched hours before anything existed. The end of the day is still early for an evening in the Americas; the Feed brings those Releases when they appear.
**Revisit if:** a source gives an air time.

### An undated episode is out with the next one of its season ([#1789](https://github.com/delicatematter/bowerbird/issues/1789))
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
**Chose:** a show's other orders (`dvd`, `absolute`, `alternate`, `regional` and the API's `altdvd` and `alttwo`) are kept on its stored row, each episode by Episode id. `title_get` serves them. Only orders the show's seasons name are read, one call per 500 episodes. A match or refresh replaces them. A source that gives none keeps the last. A rematch clears them ([choosing.md](choosing.md#readings-settled-in-1733)). Each Part keeps its Episode id until the source stops giving one.
**Over:** a field on `Title`; a table; a column per order on each Part.
**Because:** every Event that holds a Title would copy a long show's orders whole. A table needs a row in the kept-state fixture and its own delete.
**Revisit if:** reading the row for search or matching gets slow.

## What a source's facts become

### Aliases are names in Latin script only
**Chose:** a Title's aliases are its original and alternative titles in Latin script, one per spelling that matching tells apart.
**Over:** every alternative title.
**Because:** TMDB lists dozens per film, mostly other scripts and case variants. Release names use Latin script, so the rest never match and only make every answer bigger.
**Revisit if:** Trackers whose release names use another script are added.

### A show's type is Tags and a suggested Tag, nothing more
**Chose:** TMDB's `type` becomes a Show type and one Classifier Tag. `title_lookup` suggests `daily` for talk and news shows, and `anime` when a genre or keyword says Anime. Nothing applies either one, and the Classifier never gives them ([#1433](https://github.com/delicatematter/bowerbird/issues/1433)). Tags a person gave survive a match, an adoption and a refresh.
**Over:** tagging `daily` or `anime` on a match; a miniseries without season folders; suggesting the Tag in `title_search`.
**Because:** these Tags change how a show is searched ([#926](https://github.com/delicatematter/bowerbird/issues/926)), and many shows a source calls Anime are released as `S01E01`. What a person chose is never changed behind them. TMDB's search answers carry no `type`, so `title_search` would need one more request per result ([#331](https://github.com/delicatematter/bowerbird/issues/331)).
**Revisit if:** talk shows without `daily` keep missing Releases named by air date. The worker could then raise a Warning that offers the Tag.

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
**Chose:** `refresh_title` refuses an answer that lists no Parts when the last answer listed any, and changes nothing. If the last answer listed none either, the empty answer is taken ([#2170](https://github.com/delicatematter/bowerbird/issues/2170)).
**Over:** taking it, which marks every episode `dropped`; refusing whenever any Part has a number.
**Because:** one empty answer would finish an ended show's Want and stop the search for its missing episodes. A source with a bad day is far more common than one that lost a show. Where the source never listed the episodes a scan found, refusing would leave the Title Expired forever.
**Revisit if:** a source lists episodes on another call, so an empty list is normal.

### A refresh takes a new name and keeps the old one as an alias
**Chose:** the Title takes the source's name, and the old name joins its aliases. A refresh only adds aliases. A match replaces them, so a wrong match leaves none behind. The folder on disk keeps its name, and new files go where the Title's files already are. Searches use the current name only.
**Over:** a list of former names; renaming the folder; a second search under the old name.
**Because:** uploads keep the old name for a while, and matching already reads aliases. Moving a folder risks the Library for looks. A second search doubles the Tracker calls of every renamed show.
**Revisit if:** an alias the source dropped matches another show's uploads.

### A refresh of one Title goes past the File cache ([#1776](https://github.com/delicatematter/bowerbird/issues/1776))
**Chose:** `title_refresh` with a `title_id` asks the source itself. Without one, the File cache may answer. The worker goes past the cache only for a feed Release the show does not list.
**Over:** every refresh past the cache; a `fresh` input.
**Because:** a person refreshes one Title because the source has news, and the cache may hold yesterday's answer. For every show, that would spend the Rate limit on answers that rarely changed.
**Revisit if:** a page refreshes a Title without a click.

### A refresh of every show is a Task per show ([#2690](https://github.com/delicatematter/bowerbird/issues/2690))
**Chose:** `title_refresh` with no `title_id` queues one `title.refresh` Task per show, skips a show whose Task already waits, and answers how many it queued. An old `shows_refreshed` Event still reads; nothing logs a new one.
**Over:** one background loop that ends in one Event ([#1537](https://github.com/delicatematter/bowerbird/issues/1537)).
**Because:** a Task is counted in the bar, resumes after a restart and keeps its own failure. The Schedule's refresh covers only shows that are due ([#2726](https://github.com/delicatematter/bowerbird/issues/2726)) and may run beside the Tasks, so a show can be looked up twice.
**Revisit if:** a caller needs to know which Parts each show gained.

### Every filled Title is refreshed at five months ([#2140](https://github.com/delicatematter/bowerbird/issues/2140))
**Chose:** each Title is looked up again once its facts are 150 days old, one at a time, with the whole library spread over 30 days (`AgedRefresh`). A failed one waits a day, then longer, up to a week. The clock is in memory. One `metadata_expired` Warning names the Titles past 180 days.
**Over:** only Titles filled from TMDB; spreading refreshes over the whole five months; a daily cap in the store.
**Because:** TMDB's terms forbid keeping its data for more than six months. The store does not say which source filled a Title, and a show can switch. A library that aged on one day still finishes before the limit. A restart costs one lookup, never a burst.
**Revisit if:** a source's terms set a shorter limit, or the store records which source filled a Title.

### Text that nothing refreshes is dropped at five months ([#2149](https://github.com/delicatematter/bowerbird/issues/2149), [#2150](https://github.com/delicatematter/bowerbird/issues/2150))
**Chose:** no text a source describes a Title with (`title::DESCRIBED`) is kept past `METADATA_REFRESH_AGE` unless refreshed. A new Event never stores it. Retention removes it from older Events and from removed Titles, by deleting each such Event and inserting it again with its id and `seq`. A removed Title keeps `metadata_at`, so asking for it again refreshes it at once.
**Over:** deleting those Events, which loses an open Want's history; dropping the text when the Title is removed; clearing `metadata_at`, after which nothing would refill a canceled Want's Title.
**Because:** Activity names a Title by name and year, and the rest serves no history. The log refuses updates and the store is frozen, so delete and insert is the only way.
**Revisit if:** something that reads Events needs one of those fields.

### Run now of `title_refresh` looks up every filled Title once ([#2644](https://github.com/delicatematter/bowerbird/issues/2644))
**Chose:** a `schedule_run` of `title_refresh` makes every filled Title due, whatever its age, one a minute by default. A run on time keeps the five-month age.
**Over:** a shorter age for all; a second Schedule; `title_refresh` without an id taking films too, which would run them back to back.
**Because:** a Title already out is fetched only as often as its license needs ([#2245](https://github.com/delicatematter/bowerbird/issues/2245)). A fact a newer build stores, such as a rating, would take five months to arrive; Run now brings it in hours.
**Revisit if:** facts such as the rating should be renewed more often than the license needs.

### A Run now goes on after a restart ([#2654](https://github.com/delicatematter/bowerbird/issues/2654))
**Chose:** a start resumes the last Run now that `schedule_run` stored. A filled Title is still due while its `metadata_at` is before that run's start.
**Over:** a stored list of what is left; a new stored field.
**Because:** the store is frozen, and the two times already say what is left. The cost: a Title whose lookup always fails is asked again at each start, while the run is among the ten a Schedule keeps.
**Revisit if:** many Titles fail every lookup.

## Code and tests

### The metadata operations live in their own area crate
**Chose:** `title_search`, `title_lookup`, `want_match` and `title_refresh` sit in `bowerbird-metadata`, over `Arc<dyn MetadataSource>`. Each source only implements the trait.
**Over:** keeping them in the TMDB client; folding them into the engine.
**Because:** they touch the store and the Media path choice, and each source would have copied them.
**Revisit if:** a source needs an operation the others cannot answer.

### Tests run on answers recorded from TMDB
**Chose:** about forty real answers, recorded through Bowerbird's own client and the Fixture scrubber by an ignored test (`tests/record.rs` says how). Each is there for a shape: 38 seasons, specials, an anime, a daily show, a miniseries, no TVDB id, shared names, an accent, an ampersand. The film fixtures for *Dune* are written by hand.
**Over:** hand-written show answers, which got air dates, specials and empty announced seasons wrong; recording in CI, which would need a key and the network.
**Because:** only real answers show the shapes the client must survive.
**Revisit if:** the client starts reading a field the scrubber drops, or the answers grow old enough to mislead.

### Recorded answers keep their shape, not their licensed text ([#2425](https://github.com/delicatematter/bowerbird/issues/2425))
**Chose:** overviews read "Made-up overview.", episodes are "Episode SxE", and one poster is kept. A new recording is edited the same way before it is committed.
**Over:** writing every answer by hand.
**Because:** the tests need the dates, ids and numbering. The text and images are the source's licensed content, which the repository must not hold in bulk.
**Revisit if:** a test starts reading an overview, an episode name or a second image.

### TMDB's terms
[TMDB's terms](https://www.themoviedb.org/api-terms-of-use) ask for three things that bind the code. The application shows TMDB's logo and a "not endorsed or certified by TMDB" notice; [ui.md](ui.md) says how the UI does it. Content is cached for at most six months. Handing cached data to others counts as commercial use.

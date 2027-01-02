# Metadata

Everything Bowerbird knows about a film or show comes from a metadata source: its episodes, dates, names and ids. This note says which source is asked, how hard it may be asked, and what happens to what it answers. Read it before you change a source, a date rule, a refresh or the relay client. A mistake here searches for things that are not out, breaks a source's terms or spends its rate limit.

How a title is found among the answers is in [matching.md](matching.md). How the project's relay is hosted is in [relay.md](relay.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/metadata-dark.svg">
  <img src="../diagrams/metadata-light.svg" alt="A search or lookup goes to the source the settings name: the relay by default, or an own key for TMDB or TheTVDB. When the relay refuses or does not answer, the own key is asked. Each source reads its file cache first, then waits for its rate limit, then calls. An answer becomes facts in one shape and fills the title. A refusal, or no key to fall back on, raises one metadata_unavailable warning and the title keeps what it has.">
</picture>

Films and shows each have a setting that names their source. Every source answers in the same shape (`TitleMetadata`), so nothing after it knows which one was asked. A source that fails never empties a title: the stored facts stay, and one warning says so.

## Sources

| Setting | Values | Default |
| --- | --- | --- |
| `metadata.films` | `relay`, `tmdb` | `relay` |
| `metadata.shows` | `relay`, `tvdb`, `tmdb` | `relay` |

The relay needs no key. `tmdb` needs `tmdb.api_key`. `tvdb` needs `tvdb.api_key`, and a subscriber key also needs `tvdb.pin`.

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

### Every source sits behind one dispatcher
**Chose:** `Sources` picks a source by kind at each call. A field the source lacks stays absent.
**Over:** one source for both kinds; filling a missing field from the other source.
**Because:** TheTVDB numbers episodes as most release names do. *Friends* has 236 episodes there and 228 at TMDB. A tag or date from the wrong source misleads `decide` more than a missing one.
**Revisit if:** a source needs a field that another one fills.

### A failing source raises one warning
**Chose:** each source is wrapped in `Watched`. A refusal or an outage raises one `metadata_unavailable` warning, and the source's next answer closes it. Not found is an answer. When the settings stop using a source, its warning closes too (`Routing::follow`), at start and after each save.
**Because:** only an answer closes the warning, so one about a source nobody asks would stay forever.

### A source's first call after a start is tried again
**Chose:** until one call since the start has ended, a call that finds the source unavailable is tried again after 5, 10, 20 and 40 seconds (`START_WAITS`). Later calls are tried once. These are never retried: a refusal, an answer with Retry-After, and a source that cannot be used, like one with no key.
**Over:** a time window after the start; retries on every call.
**Because:** when a host starts, the network comes up a moment after Bowerbird, and the warning was no real fault. Later, an outage is news and the pacer asks again anyway.
**Revisit if:** a person's search is often the first call to a source that is down. It can wait 75 seconds plus each try's timeout.

### Switching sources keeps one title
**Chose:** a title is found by any id the two sources share, then by kind, comparable name and year. A refresh from the new source adds its ids and reads the episodes again by season and number.
- A held part keeps its file where its number still exists.
- A held part the new source does not list stays. One `parts_unlisted` warning per title names those episodes and counts their files. It says "no longer lists" only of a part an earlier match or refresh listed, and "does not list" of the rest.
- Answering `keep` marks those parts, so later refreshes stop asking. A refresh that finds some listed takes them off the warning in place, and the last one closes it.
- The warning's `paths` are read with it, not stored.

**Over:** a second title per source; deleting parts the new source lacks; matching episodes by name.
**Because:** wants, jobs and files hang off title and part ids. Episode names differ in punctuation between sources ("2000" and "2,000" in *Attack on Titan*), so only numbers can join a whole show.
**Revisit if:** a source renumbers a whole show, as with anime numbered by absolute numbers alone.

### A file with an unlisted number is read by the other lists
**Chose:** when TheTVDB's aired order lacks a held part's number, `other_order::episode_of` reads the number in TheTVDB's other episode orders and, for a special, in TMDB's list. All that have it must name one listed part, which must hold no file and be in no job. The files move to that part and the unlisted one goes. Anything else keeps the `parts_unlisted` warning.
- `with_tmdb_specials` asks TMDB only for a show that holds such a special. Its list is never stored.
- TMDB's special joins TheTVDB's by a name each list has once and an air date within 30 days.
- An episode order also needs the file name to say the episode's name.
- Absolute numbers are left out: file names write them bare.

**Over:** a numbering a person sets per show; reading a number the aired order has in another order; joining specials by the TheTVDB ids TMDB gives; trusting an order's number alone.
**Because:** a file on the wrong episode is worse than a warning. A number the aired order has says nothing of which order the file follows. A number past a season's end can be the DVD order's or the second half of a split episode, and only the name tells them apart. TMDB's TheTVDB ids for episodes point at entries TheTVDB has since replaced (*The Thick of It*, 2005).
**Revisit if:** many files keep the warning though their order is clear.

## Calls, keys and limits

### One HTTP client for every source
**Chose:** `bowerbird_http::MetadataClient` holds what all sources share: the file cache (24 hours, keyed by the URL without the key, and only an answer that reads), the rate limit, the count of requests sent, and errors that name the source. A source keeps only its address, its key (`SourceKey`) and its parsing.
**Over:** a copy per source, which had drifted apart; a trait per source.
**Because:** the sources differ only in their key, and a key is data. Leaving it out of the cache key keeps a secret out of file names.
**Revisit if:** a source needs more than a GET that answers JSON.

### One rate limit per source, and a 5xx pauses it
**Chose:** each source calls under `RateLimitKey::Metadata(name)`. One metric counts waits, labeled by `source`. A 5xx pauses the source as a 429 does: for its Retry-After, else a minute.
**Over:** treating a 5xx as a plain error, so the next call goes at once.
**Because:** a source that fails with a 5xx is rarely back a second later, and asking again adds load.
**Revisit if:** TMDB's 5xx turn out to be single failures that a retry would fix.

### Lookups nobody waits for go one a second
**Chose:** first lookups of what a scan or an import brought, and the refreshes of `metadata_refresh`, are background tasks. `Engine::work_background_at` starts at most one a second and waits for it to end, first lookups first. The source's rate limit is the only cap on calls.
**Over:** a call budget of their own beside the rate limit.
**Because:** an import brings a whole library, and what is missing of it is known only once each title is matched. The rate limit takes calls in turn, so a call a person waits for stands behind one of these at most.
**Revisit if:** a person's lookup waits long during a first import.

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
**Because:** a refusal is the one sure sign that the token ran out. A sign-in counts against the rate limit like any call.
**Revisit if:** TheTVDB refuses tokens for reasons a new one does not fix.

## The relay as a source

### `relay` has one client and one address
**Chose:** `Relay` asks the one address in `metadata.relay_url` through `RelayFormat`, with no key and no sign-in. The default address is `PROJECT_RELAY`.
- When the relay refuses or does not answer, the own key for that kind is asked if it is set: TMDB for films, TheTVDB for shows. With no key, the refusal stands.
- The address has its own rate limit and one `relay` file cache. A failed connection pauses nothing.
- An empty address makes `relay` unusable, like TMDB without a key.

**Over:** a list of addresses tried in order; the project's relay as a fallback behind an own one; TMDB as the fallback for shows; refusing to save an empty address.
**Because:** a person either uses the default relay, runs their own, or goes direct with their own keys. One address covers all three. TheTVDB as the fallback keeps the episode numbers the relay gave.
**Revisit if:** a relay that hangs makes every lookup wait for its timeout.

### A relay is asked only in its own format
**Chose:** `RelayFormat` asks for every search, film, show, TheTVDB slug and TMDB list of a show's specials. A path the relay does not serve is its refusal (404), and the own key answers if set. An answer that does not decode is `unavailable` and never cached.
**Over:** the TMDB and TheTVDB clients pointed at the relay; a version check that picks the paths.
**Because:** the relay reads each source once for everyone, and a show's several calls become one. A relay without TheTVDB still serves films.
**Revisit if:** old relays must be supported.

### The relay's rate limit is read daily and kept in `settings.yaml`
**Chose:** `RELAY_RATE_LIMIT` holds until the relay serves one at `/settings`. `Relay::follow_rate_limit` reads it at start, every 24 hours and after a save of `metadata`, and keeps it as `relay.rate_limit`, [a section no page shows](settings.md#a-section-bowerbird-writes-itself-is-on-no-page).
- No lookup waits for it. A relay that is down, or has no `/settings`, leaves the kept limit in force.
- With films and shows both from elsewhere, nothing is read.
- `/about` is read only for the credits, through the file cache.

**Over:** a limit in the document each start reads first; a task per day; a field a person can set.
**Because:** the project can slow every install down without a release, and a start has the last limit before it asks. The relay does not enforce it, so a limit read a day late costs a day at the old one.
**Revisit if:** the relay enforces it.

### One connection pool for every relay call
**Chose:** relay calls share Bowerbird's one HTTP client and its pool. A timeout fails that call and no other. An HTTP/2 connection that answers no ping within 10 seconds is closed.
**Over:** a second try on a new connection; a connection per call after a timeout.
**Because:** over HTTP/2 all calls share one connection, and without the ping a dead one would fail each call until the system gives up on it.

### A relayed answer starts Bowerbird's own clock
**Chose:** a title's age counts from the moment Bowerbird fetched it, from the relay as from a source. The relay does not say how old its row is. A row the relay has kept for 170 days still gives Bowerbird its full period.
**Over:** counting from the day the relay asked the source.
**Because:** the relay and Bowerbird are two caches with a timer each. Counted from the row's age, a title would come due early and get the same row again. The relay ends a row early when a source says the title changed ([relay.md](relay.md#change-feeds-end-a-stored-answer-early)).
**Revisit if:** a source's terms count both together.

### A relay's own refusal is told by its body
**Chose:** a 4xx whose whole body is `{"error": "<reason>"}` is the relay refusing (`forbidden`), so the own key is asked. The relay's own 404 `not_found` means the title does not exist there. Any other 4xx body came from the upstream.
**Over:** a marker header; remembering which upstream an address lacks.
**Because:** neither TMDB nor TheTVDB answers an error with that one field alone. A refusal costs the relay no upstream call, and its config can change, so a refused path is asked again each time.
**Revisit if:** an upstream answers a lone `error` field.

### An edge's page or a 426 stops calls for 5 to 60 minutes; a busy relay pauses one kind of call
**Chose:** what a relay address answers decides how long it is left alone.

| Answer | Then |
| --- | --- |
| 403, 404 or 5xx with a body that is not JSON, or none | It came from an edge in front of the relay. The address is not asked for 5 minutes. Each further page in a row adds 5 minutes, up to 60. An answer from the relay itself starts the count again, and so does a restart. The page is never shown. |
| 426 | This Bowerbird is too old. The same stop as after an edge page. |
| 429 | The address pauses for its Retry-After, as any source does. |
| 503 with Retry-After | Only searches, or only lookups, wait, at most 5 minutes. |
| Any other 5xx | The address pauses, as any source does. |

Query parameters go to the relay sorted by name, because its edge caches by the literal URL.
**Over:** a warning kind of its own; pausing the whole address for every 503; a stop of a day after one page.
**Because:** an edge that blocked one call blocks the next, and the relay cannot speak through it. A relay that restarts behind its own proxy also gives such a page (a bare 502). That is over in minutes, so the first stop is short. The relay budgets searches apart, so lookups can go on.
**Revisit if:** an edge answers JSON, or one call an hour is too many for an edge that keeps blocking.

### Every relay call names the version and a random install id
**Chose:** `bowerbird-version` and `bowerbird-install` headers go on every call to a relay, `/about` and `/settings` included, and never on a direct call. The id is 16 random bytes in hex, made at the first start and kept in `install_id` in the config folder. A new one replaces it once that file is 30 days old, looked at when Bowerbird starts and once a day. Settings > Metadata shows it.
**Over:** one id for good; a signed id with enrollment; the id in `User-Agent`; making the id at the first relay call.
**Because:** the relay only counts installs, so nothing needs a signature. An edge keeps a copy per `User-Agent`, so an id there would give every install its own copies. The first relay call is async, where a file write would block; the start is not.
**Revisit if:** the relay ever paces or refuses by the id.

### One Relay switch covers both sources
**Chose:** Settings > Metadata shows one switch over `metadata.films` and `metadata.shows`. It is on when either is `relay`. Turning it on sets both to `relay`. Turning it off sets films to `tmdb` and shows to `tvdb`, and shows their key boxes. The page counts the pair as one change. `install_rotate` makes a new install id that every clone of `InstallId` reads at once.
**Over:** a stored `relay` flag; a rotate that waits for a restart.
**Because:** a flag would say what the two settings already say. Waiting for a restart would send the old id on the next calls.
**Revisit if:** a person needs a mixed pair of sources from the page.

### One crate asks and reads each upstream and holds the relay's format
**Chose:** `bowerbird-metadata-api` writes each request to TMDB and TheTVDB, maps TMDB's and TheTVDB's JSON to `TitleMetadata`, and holds the relay's format: that type's own JSON, or a list of `SearchRow` for a search, gzipped. A direct search builds the same rows. An unknown field, show status, show type or episode order is skipped. An unknown kind is refused.
**Over:** protobuf; a second copy of `TitleMetadata` for the wire; every field of a search result.
**Because:** gzip takes back most of what protobuf saves, and JSON needs no schema or build step. A search row holds what the search bar, the folder-name matcher and the ranking read; the lookup brings the rest. Skipping unknown words lets an older install read a newer relay.
**Revisit if:** a long show's answer grows too large for one request, or a page needs another field in a search row.

### The model types live in the crate the relay links
**Chose:** `bowerbird_metadata_api::metadata_types` holds `TitleMetadata`, `Kind`, `ExternalIds`, `Language`, the name helpers and `text_enum!`. `bowerbird-core` re-exports each. `bowerbird-metadata-api` never depends on core. `JsonSchema` sits behind its `schemars` feature.
**Over:** a core feature that drops its runtime half; a copy of the types in the relay.
**Because:** the relay links 20 crates this way instead of 95. Core's runtime parts run through most of its modules, so a feature would gate half the crate.
**Revisit if:** the mapping needs a type that holds an internal id, a tag or anything else of core's.

## Dates: when a part is out

A part is searched only once it is out. The first day (`part::out_day`) of each film and episode is in BEHAVIORS.md 6.1.

### A film's dates are the earliest in any country
**Chose:** cinema is TMDB's earliest theatrical date (types 3 and 2), else its primary release date. Digital is the earliest type 4, physical the earliest type 5. Premieres (1) give no date, only the [year of the premiere](#the-year-of-a-premiere-counts-when-no-other-film-of-the-name-has-it). TV (6) does not count.
**Over:** the dates of one chosen region.
**Because:** trackers are global: a digital release in one country puts WEB releases everywhere. A premiere is a festival screening and produces no release.
**Revisit if:** profiles need to wait for a local release, such as one with dubbed audio.

### The year of a premiere counts when no other film of the name has it
**Chose:** `premiere_year` is the year of TMDB's earliest premiere (type 1), when it is before the film's own. `bowerbird_metadata::completed` keeps it only if a search for the film's name in that year finds the film and no other of its name. TMDB's `year` finds a film by any of its dates, so the search also shows another film that only premiered that year.
**Over:** taking any release one year off; taking every premiere year; a check at each release.
**Because:** some releases are named by the festival year. Of the 55,521 films with 1,000 votes or more at IMDb, 1,275 (2.3%) share their name with another film of the year before, so a year alone is no proof. The check costs one more search per match or refresh, for these films only.
**Revisit if:** TMDB's search stops finding films by their premiere.

### A film is out at its earliest date
**Chose:** the first of its cinema, digital and physical dates.
**Over:** waiting 90 days after a lone cinema date; counting a release seen on a tracker as out.
**Because:** a wait kept films back while WEB releases already existed. The cost is searching for films that have only cams, or whose only date is a premiere. Each is searched once, then left to the feeds.
**Revisit if:** films in cinemas make up much of a staggered search.

### A film with no date is out once its year ends
**Chose:** the year is read from the title each time, never stored in the part's dates.
**Over:** leaving the film `unreleased` until a source dates it.
**Because:** a source may give an old film only its year, and such a film was never searched.
**Revisit if:** films with a past year and no date are often not out yet.

### An episode is out the day after its air date
**Chose:** the start of the next UTC day.
**Over:** the start of the air date itself.
**Because:** a source gives the broadcaster's local day with no time, and most broadcasts are in the evening. The day's start searched hours before anything existed. The end of the day is still early for an evening in the Americas; the feed brings those releases when they appear.
**Revisit if:** a source gives an air time.

### An undated episode is out with the next one of its season
**Chose:** the neighbors are read each time. The stored dates stay the source's.
**Over:** writing the neighbor's date onto the part, which would look like the source's and outlive a correction; leaving the episode `unreleased`.
**Because:** sources leave dates off episodes that aired long ago. Such an episode was never searched, and it blocked its season's pack. Specials are left out because season 0 is not numbered in airing order.
**Revisit if:** a source lists an undated episode, not yet aired, ahead of aired ones.

## Episodes, numbers and orders

### Shows from TMDB keep TMDB's numbers
**Chose:** one part per TMDB episode, by season and number. Specials are season 0. Seasons are appended to the show's request, at most 20 a request.
**Over:** one request per season.
**Because:** a show of 30 seasons takes three requests.
**Revisit if:** a show's releases stop matching its parts.

### A source's absolute numbers replace the count, whole
**Chose:** `AbsoluteNumbers` uses the source's numbers when any part of the title has one. It counts across seasons only when none has. A refresh clears the number on every part the source does not number.
**Over:** always counting; filling gaps in a source's numbers with the count.
**Because:** specials and split seasons shift a count, and release names follow TheTVDB's numbers. Mixing the two could give two parts the same number.
**Revisit if:** a source numbers only some regular episodes, so the rest cannot be found by number.

### Episode orders live on the title's row, not on `Title`
**Chose:** a show's other orders (`dvd`, `absolute`, `alternate`, `regional` and the API's `altdvd` and `alttwo`) are kept on its stored row, each episode by episode id. `title_read` serves them. Only orders the show's seasons name are read, one call per 500 episodes. A match or refresh replaces them. A source that gives none keeps the last. A rematch clears them ([choosing.md](choosing.md#readings)). Each part keeps its episode id until the source stops giving one.
**Over:** a field on `Title`; a table; a column per order on each part.
**Because:** every event that holds a title would copy a long show's orders whole. A table needs its own delete.
**Revisit if:** reading the row for search or matching gets slow.

## What a source's facts become

### Aliases are names in Latin script only
**Chose:** a title's aliases are its original and alternative titles in Latin script, one per spelling that matching tells apart.
**Over:** every alternative title.
**Because:** TMDB lists dozens per film, mostly other scripts and case variants. Release names use Latin script, so the rest never match and only make every answer bigger.
**Revisit if:** trackers whose release names use another script are added.

### A show's type is a fact for automations, nothing more
**Chose:** TMDB's `type` becomes a show type, which the shipped automations read. They tag a talk or news show `daily`. A show from Japan whose genre is Anime or Animation they tag `anime`.
**Over:** only suggesting the two when a person adds a show; a miniseries without season folders.
**Because:** a person can see what gives them, take the tag off or turn it off.
**Revisit if:** shows tagged `anime` whose releases are named `S01E01` are found less often with the tag.

### TheTVDB's genres are taken as given
**Chose:** its genre names are stored unmapped.
**Over:** mapping them onto TMDB's names, which would be guesswork to keep up.
**Revisit if:** the media path choice must work the same across sources.

## Refreshes

### A refresh adds and redates, never changes a state
**Chose:** `refresh_title` adds parts it has not seen as `Announced::Later`, so the want's scope decides if they are wanted. It rewrites the dates of known parts. It leaves their states, and any part the source dropped, alone.
**Over:** working out states again from the new dates; deleting dropped episodes.
**Because:** a known part may be in the middle of a job or in the library. A dropped episode may still have a file, its jobs and refusals name it, and a source can leave episodes out for a while. `mark_out` already moves a part on once its date passes.
**Revisit if:** postponed episodes stay `missing` long enough to waste searches.

### An answer with no episodes is a failed refresh
**Chose:** `refresh_title` refuses an answer that lists no parts when the last answer listed any, and changes nothing. If the last answer listed none either, the empty answer is taken.
**Over:** taking it, which marks every episode `dropped`; refusing whenever any part has a number.
**Because:** one empty answer would finish an ended show's want and stop the search for its missing episodes. A source with a bad day is far more common than one that lost a show. Where the source never listed the episodes a scan found, refusing would leave the title Expired forever.
**Revisit if:** a source lists episodes on another call, so an empty list is normal.

### A refresh takes a new name and keeps the old one as an alias
**Chose:** the title takes the source's name, and the old name joins its aliases. A refresh only adds aliases. A match replaces them, so a wrong match leaves none behind. The folder on disk keeps its name, and new files go where the title's files already are. Searches use the current name only.
**Over:** a list of former names; renaming the folder; a second search under the old name.
**Because:** uploads keep the old name for a while, and matching already reads aliases. Moving a folder risks the library for looks. A second search doubles the tracker calls of every renamed show.
**Revisit if:** an alias the source dropped matches another show's uploads.

### A refresh of one title goes past the file cache
**Chose:** `title_refresh` with a `title_id` asks the source itself. Without one, the file cache may answer. The worker goes past the cache only for a feed release the show does not list.
**Over:** every refresh past the cache; a `fresh` input.
**Because:** a person refreshes one title because the source has news, and the cache may hold yesterday's answer. For every show, that would spend the rate limit on answers that rarely changed.
**Revisit if:** a page refreshes a title without a click.

### A refresh of every show is a task per show
**Chose:** `title_refresh` with no `title_id` queues one `title.refresh` task per show, skips a show whose task already waits, and answers how many it queued.
**Over:** one background loop that ends in one event.
**Because:** a task is counted in the bar, resumes after a restart and keeps its own failure. The schedule's refresh covers only shows that are due and may run beside the tasks, so a show can be looked up twice.
**Revisit if:** a caller needs to know which parts each show gained.

### Every filled title is looked up again by its release date
**Chose:** one schedule, `metadata_refresh`, hourly. A run, on time or by Run now, queues each filled title whose stored facts are too old by the table in BEHAVIORS.md 6.3.

- An ended show counts from its last air date, a film from its earliest date (`pacing::refresh_age`).
- The age counts from `metadata_at`, which every match and every successful lookup set, whoever answered: the source, the relay or the file cache.
- Each is a background `title.refresh` task ([tasks.md](tasks.md#a-background-task-is-a-run-apart-that-no-page-shows)). `Engine::work_background_at` runs [one a second at most](#lookups-nobody-waits-for-go-one-a-second), after first lookups. The shortest-lived facts go first.
- A failed lookup keeps the stored facts. Its task is queued again with a later `not_before`. When the source does not know the title (`not_found`), that is a day on, then longer, up to a week. Any other failure is a fault that ends by itself: 5 minutes on, 5 more for each in a row, an hour at most (`pacing::fault_wait`), and past the file cache, which may hold a show's answer with no episodes. `task::Failures` counts the two apart.
- A lookup the source never answered for (`OperationError::held_back`) is not a failed one, through the relay or with an own key: a call not sent, such as during a pause or with the quota spent, a wait the source asked for, or an edge's page. The task's `not_before` is when the error's Retry-After ends, or an hour on when there is none. The source's own error counts as failed, though a 5xx pauses the source: without a growing wait, one title it cannot answer would pause it for all again and again. So does the relay's own error when the own key was held back.
- `cache_clear` makes every title due once (`Engine::make_titles_due`): it sets `refresh_due`, which the next answer clears, and cancels the tasks put off. `metadata_at` stays, since the age of a title's text is read from it.
- A removed film is looked up at 180 days, with no event and no new id, so it never merges with a title of the library.
- [A feed release for an unlisted episode](searching.md#a-feed-release-for-an-unlisted-episode-looks-its-show-up-again) still looks its show up at once.

**Over:** a Run now that looks up every title or skips a wait; every title at one age, five months, with a warning past six; a second rule for wanted shows and films not out yet; asking as rarely as the relay does; a day's wait for every lookup that got no metadata, which held a title back long after the relay was asked again.
**Because:** a show that airs and the date of a film to come change any day, and an old film hardly ever. The relay keeps its own cache with its own clock, so it is what spares the sources, and Bowerbird can ask often enough that its own facts are not stale. The budget bounds a run whatever is due: a 5,000-title library whose facts are all too old after an upgrade takes at least 1.4 hours through the relay. With 300 shows that air, 100 films new or to come, 1,600 titles under 5 years and 3,000 older, it then sends about 20 an hour.
**Revisit if:** a source's limit falls below 60 calls a minute.

### Text that nothing refreshes is dropped
**Chose:** the text a source describes a title with (`title::DESCRIBED`) goes once a title is `METADATA_LIMIT` past its last refresh, or `METADATA_UNREFRESHED_LIMIT` for a removed show, which nothing refreshes. A show in the library keeps its status and episode orders. An event never stores the text. A title keeps `metadata_at`, so asking for a removed one again refreshes it at the next run. `METADATA_LIMIT` is 181 days, the shortest six months: the oldest facts are due at 180, which leaves a day of runs to renew them.
**Over:** dropping the text when the title is removed; clearing `metadata_at`, after which nothing would refill a canceled want's title.
**Because:** Activity names a title by name and year, and the rest serves no history. A show's status and orders decide whether its want is done and which episodes a pack holds, so dropping them would change what is downloaded.
**Revisit if:** something that reads events needs one of those fields.

## Code and tests

### The metadata operations live in their own area crate
**Chose:** `metadata_search`, `metadata_lookup` and `title_refresh` sit in `bowerbird-metadata`, over `Arc<dyn MetadataSource>`. Each source only implements the trait.
**Over:** keeping them in the TMDB client; folding them into the engine.
**Because:** they touch the store and the media path choice, and each source would have copied them.
**Revisit if:** a source needs an operation the others cannot answer.

### Tests run on made-up answers in the source's format
**Chose:** no answer from a source is kept in the repository. `tests/format.rs` in `bowerbird-metadata-api` builds an answer and tries every field missing, `null`, empty and of another type. The fixtures beside `bowerbird-metadata`'s tests hold one small made-up show or film per shape the client and the matching handle. `tests/tmdb_live.rs`, run by hand, checks that TMDB still answers in that format.
**Over:** recorded answers, which were licensed data in bulk; recorded answers with the text replaced, which still held the source's dates and ids; a property-test library, as the fields and the values to try are few enough to try them all.
**Because:** the format is what the code depends on, and it is not the source's content. The cost: an oddity of a real answer that nobody thought of shows up only in use.
**Revisit if:** a real answer breaks the reading. Add its shape to the format tests, with made-up values.

### TMDB's terms
[TMDB's terms](https://www.themoviedb.org/api-terms-of-use) ask for three things that bind the code. The application shows TMDB's logo and a "not endorsed or certified by TMDB" notice; [ui.md](ui.md) says how the UI does it. Content is cached for at most six months. Handing cached data on as a data set for AI training counts as commercial use.

# Metadata

### Earliest date anywhere, by TMDB release type
**Chose:** cinema is the earliest theatrical or limited theatrical date (types 3, 2) in any country, falling back to the primary release date; digital is the earliest type 4, physical the earliest type 5. Premieres (1) and TV (6) do not count.
**Over:** one configured region's dates.
**Because:** Trackers are global: a digital release in one country puts WEB rips everywhere. Premieres are festival screenings that produce no Releases.
**Revisit if:** Profiles need to wait for a local release, e.g. for dubbed audio.

### A film is out at its earliest date ([#2516](https://github.com/delicatematter/bowerbird/issues/2516))
**Chose:** a film is out on the first of its cinema, digital and physical dates. The project ruled it.
**Over:** waiting 90 days after a lone cinema date; counting a Release seen on a Tracker as out (#2366).
**Because:** the wait kept films Not out yet while WEB Releases were already on Trackers. A film in cinemas with only cams finds nothing acceptable, and the backlog search's minimum interval (a day by default) bounds what that costs. A film whose only date is a premiere, through the primary-date fallback, is out on that day; we accept that cost too.
**Revisit if:** the backlog search spends much of its day on films in cinemas.

### A film with no date is out once its year ends ([#2360](https://github.com/delicatematter/bowerbird/issues/2360))
**Chose:** a film with no cinema, digital or physical date is out from 1 January after its year. The year is read from the Title each time, not stored in the Part's dates. With no year, it stays `unreleased`.
**Over:** leaving it `unreleased` until a source dates it.
**Because:** some sources give an old film only its year, and such a film was never searched.
**Revisit if:** films with a past year and no date turn out to be unreleased often.

### An undated episode is out with the next one of its season ([#1789](https://github.com/delicatematter/bowerbird/issues/1789))
**Chose:** an episode with no date is out on the first day a later episode of its season is out. Its stored dates stay the source's; `part::out_day` reads the neighbors each time. Specials are left out.
**Over:** writing the neighbor's date onto the Part; leaving it Unreleased until the source dates it.
**Because:** sources leave dates off episodes that have long aired, and such an episode was never searched and blocked its season's pack. A written date would look like the source's and outlive a later correction. Season 0 is not numbered in airing order, so a later special says nothing about an earlier one.
**Revisit if:** a source lists an undated episode ahead of aired ones that has not aired.

### An exact tie takes the source's first; anything else needs a match
**Chose:** `want_match` with no id and the worker share one rule (`bowerbird_metadata::pick`). When several results have exactly the Title's name or original name (as `title::comparable` sees them) and its year, the source's first wins once the files on disk have not settled it (`find`, for shows); a show with no year needs only the name. A looser tie (a film with no year, a stripped suffix, an alias, a year off) marks the Title `needs_pick`; the worker stops trying it until `want_match` gets an id or `want_add` asks again with ids it lacked. The Title keeps `namesakes`, its place among those of its name and year; a wrong first is matched again with `title_refresh` and an id.
**Over:** asking a person at every exact tie; the source's order breaking loose ties too.
**Because:** a scan would leave many folders waiting on exact ties. This assumes that the source lists the best-known first. A near match (another year, another name) is still a person's call. The original name counts because TMDB searches it too (#116).
**Revisit if:** a library shows the first of an exact tie wrong often.

### A long name that finds nothing is asked once more by its start ([#2023](https://github.com/delicatematter/bowerbird/issues/2023))
**Chose:** every search by name (`by_name::search`: the match, `title_search`, the search that places namesakes) that the source answers with nothing asks once more with the name cut before its first " with ", ": " or " - ". The answers are ranked against the whole name, so one named exactly that is an exact fit.
**Over:** cutting at "and" or "&" too; trying shorter and shorter names; a retry per source.
**Because:** Skyhook found nothing for a show's whole "<Name> with <Host>" name and found it, listed under that whole name, by "<Name>". "and" and "&" join names ("Salt & Pepper"), so a cut there finds another show. One retry is at most one more call per lookup, and the File cache keeps it like the first. Ranking against the whole name means a wider answer makes nothing a better fit than before.
**Revisit if:** names the source misses whole keep reaching Unmatched for another joining word.

### A Want matched by id costs one more search
**Chose:** `find_for_want`: after a lookup by id, one search for the found name and year places it among its namesakes. An adopted Title skips it, except one a folder id created (`named_by_folder`), and no file joins that one by name until it is placed first.
**Over:** guessing "not shared"; searching again when the folder is made; searching for every adopted Title.
**Because:** `want_add` from the UI passes ids, so a lookup alone never sees a namesake, and the less-known of two would get the plain folder its namesake owns. A plain folder means the source's first, so a Title a folder id made must not take its files before the source says it is the first. Other adopted Titles have their folders already.
**Revisit if:** Wants arrive in bulk (an Import) and the extra search starves the budget.

### One ranking decides which search result a Title gets
**Chose:** one ordered list; the first rule that settles it wins (`pick`, `find`, `find_adopted`).
1. An id in the folder's name is looked up, never searched.
2. A result with exactly the Title's name or original name and its year (a show with no year: the name) is taken.
3. Of several such, the only one listing every episode on disk wins; else the source's first (#1042).
4. Only when no result is exact: the name without the source's trailing year or country ("Copper Street (2009)"), or an alias, with the year. A show with no year keeps its suffixed namesakes beside the exact one (#1031). When nothing agrees and the source's search answer lists no aliases (TMDB, the relay), each result of the year is looked up for them, at most 8 (#2362).
5. Only when nothing has the year: a year one off.
6. Of several from 4 and 5, the only one listing every episode on disk wins, at most 8 looked up; else a question.
7. One from 4 or 5 is a Near match. For a Title a scan adopted, its files outrank it: a different name they give is searched, and an exact match there wins while another Near match makes a question. A Near match that does not list every episode on disk is a question, unless those it lacks are at most 1 in 50 of them and all in seasons after its last; they get the `parts_unlisted` Warning.
8. When nothing agrees, the files' name is searched once under the same list.

**Over:** an alias or suffix as the equal of an exact name; a cap of 3 lookups; taking a Near match the files contradict.
**Because:** scans found an alias or suffix tying with an exact match (many Titles asked), 4 and many country namesakes never checked (many files), a suffix match beating the files' name (many files on the wrong show), and the many show's many files on its 1975 namesake before #1031. A third scan found a long show asked because the source files its newest season under a separate show (#1194); a namesake from another decade lacks episodes inside its own seasons, or many more. Weaker evidence counts only when stronger is absent, and a wrong Title is worse than a question. A lookup is one call, paced by the Call budget; many covers a show listed in half a dozen countries, and past that the reason says so. TMDB finds a film by an alternative title and answers without it, so a file under that name found its film and still matched nothing; a miss there now costs up to 8 lookups per name searched.
**Revisit if:** a library shows this list ranking a right result below a wrong one: change the list, not a rule beside it.

### Show and film tests run on answers recorded from TMDB
**Chose:** about forty real calls, recorded through Bowerbird's own client and rate limit by an ignored test (`tests/record.rs`, which says how to run it), trimmed of fields the client never reads and stored compact (about 400 KB) in `crates/bowerbird-tmdb/tests/fixtures/recorded`. Overviews, extra images and episode names are then replaced by made-up text (#2425); everything else is as served. Each title is there for a shape: 38 seasons, specials, an anime, a daily show, a miniseries, no TVDB id, shared names, an accent, an ampersand. The film fixtures for Dune stay hand-written.
**Over:** hand-written show answers, which had the wrong air dates (a day late), no specials and no announced-but-empty season; recording on every CI run.
**Because:** only real answers show the shapes the client must survive, and CI must not need a key or the network.
**Revisit if:** the client starts reading a field the trim drops (`BULKY` in `tests/record.rs`), or the answers go stale enough to mislead.

TMDB's terms (read once at themoviedb.org/api-terms-of-use, 2026-12-12) ask for the TMDB logo and a "not endorsed or certified by TMDB" notice in the application, forbid caching their content for more than six months, and treat handing cached datasets to others as commercial use. Not verified: whether test Fixtures count as caching under the six-month rule (if so, record again by 2027-06). The UI shows the notice in words, without the logo (docs/architecture/ui.md).

### A Title a scan adopted is matched like a Want, by the worker
**Chose:** the worker matches each adopted Title with no Want and no metadata through `find_for_adopted` (its ids, else `pick`, with its episodes and files' name on disk), oldest first, with the match backoff Wants have. Needs a match lives on the Title, and match attempts are kept per Title, so one shape serves both; `title_refresh` takes the same step, unless given an id to pick. `title.metadata_at` marks a Title filled in, since ids alone come from containers and `.nfo` files too.
**Over:** a Want per adopted Title before its match (the scan gives one only once it is matched, [library.md](library.md)); a second Needs a match flag and attempt table for adopted Titles; looking up during the scan.
**Because:** a person's films should get Tags, ids and posters without asking (BEHAVIORS.md 8.6), but hundreds at once must not hammer the source (BEHAVIORS.md 7.4). Keeping the queue in the store resumes it after a restart. A match that names a Title already held under another row is left with that reason; a refresh of that other row merges it in when that loses nothing (below).
**Revisit if:** many adopted Titles need a pick: the list becomes a queue for a person.

### A new Want on a matched Title takes its match ([#2016](https://github.com/delicatematter/bowerbird/issues/2016))
**Chose:** `ask_in` writes the new Want matched when `title.metadata_at` is set and the stored Parts list all the Scope can take now (`scope_listed`). Otherwise the worker matches it as before.
**Over:** matching every new Want again, which is a refresh nobody asked for.
**Because:** a second match replaced the poster, genre and Tags when the person asked only for an episode, and it looked like damage. The stored list is as old as the last fill, and a Want done with `future` off is never refreshed: an ask naming an episode or season the list lacks, or whole seasons with `future` off, would never see what aired since. The match reads the current list.
**Revisit if:** those matches still replace a poster or Tags people chose to keep; then look the show up by id at the ask and take its Parts alone.

### A folder name that finds nothing or only a Near match tries the files' name
**Chose:** when the search for an adopted Title's name finds nothing or only a Near match, the worker searches once more by the name its video files give (`files_name`), only if that differs from the Title's. When files give different names and the folder's name found nothing, the Title needs a match, and the reason lists the names (#1032).
**Over:** the files' name first; the most common name among files that disagree; searching every name the files give.
**Because:** Sonarr and Radarr named most folders from the source, so the folder is right far more often. But a working name (`Night Raid 2 ()`) or a dropped "The" left whole shows unmatched. A folder holding two shows puts one show's files on the wrong Title whichever name wins. The extra search is spent only on a Title that found nothing or only a Near match.
**Revisit if:** many Titles need a pick because one stray file disagrees.

### Adopted Titles have their own budget, counted in requests
**Chose:** a token bucket of 100 calls a minute (capped at each round at the lowest `rate_limit.calls` of the chosen Metadata sources; burst 10), spent by the requests each match sent past the File cache (`MetadataSource::requests_sent`, counted by each source's own client), run by its own worker loop every second. Wants and show refreshes keep the one-a-minute match pacer and go first in `Engine::pace_at`.
**Over:** the shared match pacer (a thousand Titles would take most of a day); one budget per Title; the HTTP rate limiter alone; an estimate of TMDB's request shape, which charged Skyhook and Radarr's metadata service for calls they never make.
**Because:** a TMDB show costs one request plus one per 20 seasons, so a budget per Title would overrun the source on long shows; a cached answer costs nothing. Requests other callers send during a match count too, which errs on the safe side. Leaving a sixth of TMDB's limit unspent means a Want's lookup never queues behind a library. Run alone, the limiter would let a first import hold the worker's tick for minutes.
**Revisit if:** Wants' matches during a first import starve the adopted budget.

### A Radarr search result is the film, not asked for again
**Chose:** `MetadataSource::searches_whole`: when it says so, `find` takes the result `pick` chose as the match instead of looking it up. Radarr's metadata service says so for films; TMDB and Skyhook do not.
**Over:** looking up every pick.
**Because:** `/search` and `/movie/{id}` answer the same Movie (the recorded Dune fixtures are identical), and the Call budget paces per request, so a second request per film doubles a first scan's matching (#419). Skyhook's search answers lack episodes, TMDB's ids and seasons.
**Revisit if:** Radarr's search answer drops a field `Movie` reads.

### The metadata operations live in their own area crate
**Chose:** `title_search`, `title_lookup`, `want_match` and `title_refresh` sit in `bowerbird-metadata` over `Arc<dyn MetadataSource>` (`Sources` picks one by Kind); each source crate only implements the trait.
**Over:** keeping them in the TMDB crate, or folding them into the engine.
**Because:** these touch the store and the Media path choice, and each source would have copied them. The engine already owns the worker and Jobs, and needs only `find` from here.
**Revisit if:** a source needs an operation the others cannot answer.

### One HTTP client for every Metadata source
**Chose:** `bowerbird_http::MetadataClient` holds what the three sources share: the File cache keyed by URL without the credential, the Rate limit, the count of requests sent, and failures named for the source. A source keeps its address, its key (`SourceKey`) and its parsing.
**Over:** a copy per source (they had drifted: TMDB mapped a refusal differently); a trait per source.
**Because:** nothing differs between the three but the credential, which is data, not behavior.
**Revisit if:** a source needs more than a GET answering JSON.

### One `tmdb.api_key` takes either TMDB key, told apart by shape
**Chose:** a JWT-shaped key (three dot-separated base64url parts) is a v4 read access token, sent as `Authorization: Bearer`; anything else goes as the v3 `api_key` query parameter. The File cache is keyed by the URL without the key.
**Over:** a second `tmdb.read_access_token` setting.
**Because:** the two shapes never overlap, and an operator pastes whichever the account page shows. Keying the cache without the key keeps a Secret out of file names and lets both forms share entries.
**Revisit if:** TMDB issues a key of a third shape.

### Shows from TMDB, numbered as TMDB numbers them
**Chose:** with `metadata.shows: tmdb`, one Part per TMDB episode, keyed by season and number; specials are season 0; seasons are appended to the show request.
**Over:** one request per season.
**Because:** appending keeps a 30-season show to three requests under its Rate limit.
**Revisit if:** releases for a show stop matching its Parts.

### An episode is out the day after its air date, in UTC
**Chose:** an air date alone makes a Part out at the start of the next UTC day (`ReleaseDates::out_day`).
**Over:** the start of the air date in UTC.
**Because:** TMDB gives the broadcaster's local day with no time, and most broadcasts are in the evening, so the day's start searched hours before anything existed. Out is also the one date guard left: a Release for an episode not out is not taken. The end of the day is still early for an evening broadcast in the Americas; the Feed brings those Releases when they appear.
**Revisit if:** the metadata gives an air time: it would replace the day in `out_day`.

### Aliases are Latin-script names only
**Chose:** a Title's aliases are TMDB's original title and alternative titles (appended to the lookup), keeping names in Latin script and one per spelling the title match tells apart.
**Over:** every alternative title.
**Because:** TMDB lists dozens per film, mostly other Adapters and case variants; release names are Latin, so the rest never match and only swell every Title in `title_list`.
**Revisit if:** Trackers for other Adapters are added.

### A refresh adds and redates, never changes a state
**Chose:** `refresh_title` adds Parts it has not seen through `want::add_part` as `Announced::Later`, so the Want's Scope decides whether they are wanted; it rewrites release dates of known ones and leaves their states and any Part the source dropped alone.
**Over:** re-deriving states from the new dates, or deleting dropped episodes.
**Because:** a known Part may be mid-Job or in the Library; `mark_out` already flips `unreleased` once a date passes. A dropped episode may still have a file.
**Revisit if:** postponed episodes sit in `missing` long enough to waste Searches, or the File cache (24 hours) makes a moved air date or new episode arrive too late.

### Every filled Title is refreshed by age, whatever its source ([#2140](https://github.com/delicatematter/bowerbird/issues/2140))
**Chose:** each Title a source filled in is looked up again from five months old (`AgedRefresh`), spaced over 30 days and kept in memory; one `metadata_expired` names the Titles past six months.
**Over:** only TMDB-sourced Titles; a per-Title offset spreading refreshes over the whole five months; a daily cap in the store.
**Because:** TMDB's terms cap how long its data is kept. The store does not say which source filled a Title, every film source is TMDB's data, and a show can switch sources; refreshing a TheTVDB show too costs about one call a day for 150 shows. Spacing over 30 days finishes a library that aged on one day before the limit; spreading over five months would not, on a first start. In memory, a restart costs one lookup at once, never a burst.
**Revisit if:** a source's terms set a shorter limit, or the store records which source filled a Title.

### Run now of `title_refresh` looks up every filled Title once ([#2644](https://github.com/delicatematter/bowerbird/issues/2644))
**Chose:** a `schedule_run` of `title_refresh` makes every filled Title due, whatever its age, at the worker's start spacing (one a minute by default). An on-time run keeps the five-month age.
**Over:** a shorter age for every Title; a second Schedule for source facts; `title_refresh` without an id taking films too, which refreshes back to back.
**Because:** the project ruled that a Title already out is fetched only as its license needs (#2245). What a newer build stores, such as a rating, would wait five months; Run now fills it in hours, paced with matches.
**Revisit if:** the project wants facts such as the rating renewed more often than the license needs.

### A Run now of `title_refresh` resumes at a start from its stored run ([#2654](https://github.com/delicatematter/bowerbird/issues/2654))
**Chose:** a start resumes the last asked `title_refresh` run that `schedule_run` stored. A filled Title is still due while its `metadata_at` is before that run's start. The Run now ends once none is due.
**Over:** a stored list of the Titles still due, or a new stored field for the Run now.
**Because:** the store is frozen, and the run and each Title's `metadata_at` already say what is left. The cost: a Title whose every lookup fails is looked up again at each start, while the run is among the ten a Schedule keeps.
**Revisit if:** many Titles fail every lookup, or `schedule_run` keeps fewer runs.

### Source text nothing refreshes is dropped at five months ([#2149](https://github.com/delicatematter/bowerbird/issues/2149), [#2150](https://github.com/delicatematter/bowerbird/issues/2150))
**Chose:** the rule is one: no text a source describes a Title with (`title::DESCRIBED`) is kept past `METADATA_REFRESH_AGE` unless refreshed, whichever source sent it. An Event never stores it; Retention drops it from Events logged before and from removed Titles, deleting and re-inserting each such Event with its id and `seq`. A removed Title keeps `metadata_at`, so asked for again it is refreshed by age at once.
**Over:** deleting those Events (an open Want's history would go); dropping a Title's text at its removal (asked again within five months it would lose its aliases for nothing); clearing `metadata_at` so asking again matches anew (a canceled Want keeps its match, so nothing would ever refill it); a start rewrite.
**Because:** Activity names a Title by name and year; the rest serves no history. The log refuses updates and the store is frozen, so delete and re-insert is the one way to keep the row.
**Revisit if:** an Event reader needs one of those fields.

### A person's refresh of one Title goes past the File cache ([#1776](https://github.com/delicatematter/bowerbird/issues/1776))
**Chose:** `title_refresh` with a `title_id` looks the Title up inside `past_the_cache`. Without one, the File cache answers; the worker goes past it only for a feed release the show does not list (3.13).
**Over:** every refresh past the cache; a `fresh` input, since a click on one Title always means the person wants news.
**Because:** a person refreshes one Title because the source has news, such as a new season, and the cache may hold the day-old answer without it. That costs one lookup per click. A refresh of every show is hundreds of lookups the daily run already makes; past the cache it would spend the Rate limit on answers that rarely changed.
**Revisit if:** the page refreshes a Title without a click.

### An answer with no episodes is a failed refresh
**Chose:** `refresh_title` refuses an answer that lists no Parts while a numbered Part is one the last answer listed (`listed`, not `dropped`), and changes nothing. The worker logs it as a failed refresh. `title_refresh` over all shows lists it, like any refused refresh, under `failed`; for one Title it answers a Conflict. With no such Part, as when the source never listed the episodes a scan found, the answer is taken ([#2170](https://github.com/delicatematter/bowerbird/issues/2170)).
**Over:** taking the answer, which marks every episode `dropped`; refusing it whenever any Part is numbered.
**Because:** one empty answer would make an ended show's Want done and stop searching its missing episodes until the next good refresh. A source that really loses a whole show is far rarer than one with a bad day. Where the source never listed them, the empty answer is no news, and refusing it never stamped the Title, so it read Expired forever. A show whose source lost its episodes keeps refusing and reads Expired at six months: its stored episodes are that old.
**Revisit if:** a source lists a show's episodes on another call, so an empty list is normal for it.

### A wrong match is changed by picking again
**Chose:** `title_refresh` with an id on a matched Title matches it to that entry in place (`want::rematch`), from the Title page's picker. Its Parts are read against the new entry by season and number, so files stay on their Parts; a held Part the entry does not list gets `parts_unlisted`, an empty one is skipped. The Want, Profile, Media path and folder stay. Refused while a Part is searching, downloading or processing. The old entry's searches stop counting (#1901): the Want's `matched_at` moves to the change.
**Over:** a new operation; removing the Title and adopting its files again; renaming the folder when Bowerbird placed it; a new field marking the change, as `matched_at` already says when the Want took its match.
**Because:** a scan can put a show's episodes on its older namesake, and removing loses the Want and Profile. `title_refresh` already picks for an unmatched Title, so the page and agents use one call. The folder keeps its name as after a rename (below): moving 160 files is a risk for a cosmetic gain, and #1042 never renames a folder that exists. A Job mid-flight was judged against the old entry.
**Revisit if:** a wrong match's folder name misleads a media server, or people re-match often enough to want the folder to follow.

### A refresh takes a new name and keeps the old one as an alias
**Chose:** a refresh sets the Title's name to the source's and merges the old name and old aliases into the source's aliases, so the alias list only grows. A match, by contrast, replaces the aliases, so a wrong pick's do not linger. The folder on disk keeps the old name: new files go into the folder the Title's files are already in. Searches ask with the current name only.
**Over:** a separate list of former names; renaming the folder; a second search under the old name.
**Because:** uploads keep the old name for a while after a rename, and matching already reads aliases. Moving a folder risks the Library for a cosmetic gain. A second search doubles Tracker calls for every renamed show.
**Revisit if:** a source drops a wrong alias and the kept copy matches another show's uploads.

### The metadata crate writes `match_attempt`
**Chose:** `bowerbird_metadata::record_attempt` writes the engine's `match_attempt` table, and its Record, `MatchAttemptRecord`, lives beside it; clearing, reading and the table stay in the engine.
**Over:** keeping the writer in the engine.
**Because:** `title_refresh` (metadata) records misses too, and the engine depends on metadata, not the reverse. A manual refresh that misses counts as an attempt, so it lengthens the worker's backoff for that Title.
**Revisit if:** another crate needs to write the table, or the backoff should count only the worker's tries.

### A show's type is Tags and a suggested Tag, nothing more
**Chose:** TMDB's `type` becomes a Show type on the Title and one Classifier Tag. Talk and news shows suggest the Tag `daily` in `title_lookup` (`suggested_tags`); nothing applies it. A show whose genre or keyword is Anime suggests `anime` the same way. The Classifier never gives `daily` or `anime`, whatever word the metadata holds (#1433). A Title keeps the Tags a person gave, through match, adoption and refresh. `title_search` says nothing of it.
**Over:** tagging `daily` or `anime` on match; keeping a classified `anime` through refresh; a miniseries layout without season folders; suggesting the Tag in `title_search`.
**Because:** the project's ruling on #331: the Tags slice the Library and steer which Media path a Title goes to, a miniseries keeps its season folder for simplicity, and what a person chose is never changed behind them. Design #926: a numbering Tag changes how a show is searched, and many shows the source calls Anime are released as `S01E01`. TMDB's search answers carry no `type` (see the recorded `search_tv_*`), so `title_search` could say it only at one more request per result; `title_lookup` is already the preview before `want_add`.
**Revisit if:** talk shows without `daily` keep failing to find releases dated by air date: then the worker could raise a Warning offering the Tag.

### Local search ranks Title rows and recent search answers, in memory
**Chose:** `title_search` with `local: true` reads every Title row (held, wanted or neither) and the Searched cache, a Memory cache (`searched_titles`, 24 h, 5,000 entries) of every Metadata source search answer, and ranks them in Rust by `title::comparable`: whole name, start of the name, start of a later word, aliases counting. Each title once: a Title row wins over a search answer with its TMDB id, or its Kind, name and year while it has none.
**Over:** a table of search answers in SQLite; searching the File cache, which is keyed by URL; SQL `LIKE`, which cannot see `Spider-Man` in `spiderman`.
**Because:** a ranking by comparable names needs every name in Rust anyway, and 563 Titles rank in about 1.5 ms of server time. SQLite holds state, never cache (`bowerbird-cache`); the answers are the source's, gone at a restart and kept no longer than their File cache.
**Revisit if:** the Library grows past tens of thousands of Titles (precompute the comparable forms).

### Search ranks the better known by its vote count
**Chose:** after the name's fit and the asked year, search ranks by Votes, the source's vote count, not by popularity. The local answer's order is total (`Ranked::order` in `bowerbird-metadata/src/local.rs`).
**Over:** TMDB's `popularity`; keeping the source's order.
**Because:** #1897: a 22-minute short ranked above the well-known feature of its name and year, and Enter took it. Ties kept the Searched cache's hash order, which changed between calls. `popularity` is a trending score that moves daily, and only TMDB gives it; a vote count is in every film and show source but TheTVDB, already in its answer. TheTVDB's stand-in is below.
**Revisit if:** a famous Title with few votes at one source ranks below an obscure namesake.

### Films and shows rank together by Votes
**Chose:** `title_search` without a Kind asks the film and the show source and ranks one list by `SearchOrder` (`local.rs`), the key local search uses too. Votes are compared across Kinds as counted; a result with neither Votes nor a stand-in counts as zero. When any result holds the typed name, results that do not are left out (#2026).
**Over:** taking turns between the film and show lists; a show's popularity from its detail page; keeping every answer the source gave.
**Because:** turns put a same-named obscure film above the famous show whenever films went first. A detail page per result is one more call each. Skyhook carries `rating.count` on its search results; TheTVDB counts none, so each name language stands in for `VOTES_PER_NAME_LANGUAGE` (#2031).
**Revisit if:** one source's counts run so far below another's that a known show ranks under a film few have heard of.

### TheTVDB's shows stand in 500 Votes per language they are named in ([#2031](https://github.com/delicatematter/bowerbird/issues/2031))
**Chose:** TheTVDB counts no Votes. Its search answer's `translations` and its record's `nameTranslations` list the languages a show is named in, kept as `TitleFacts::name_languages`. `SearchOrder` reads 500 Votes for each where `votes` is absent. A Title stored before this has neither and counts zero until its next refresh.
**Over:** zero, which put every TheTVDB show under every rated film of its name; its `score`, a popularity on another scale that only a call per show reads; writing the stand-in into `votes`, which `title_get` would serve as people who rated.
**Because:** editors translate a show's name into more languages the more widely it is watched, and the answer already holds them, so the stand-in costs no call. A famous show is named in dozens of languages and a famous film has tens of thousands of Votes; an obscure show is named in one or two and an obscure film has a few dozen. 500 sets those side by side.
**Revisit if:** with a `tvdb.api_key`, a known show still ranks under an obscure film of its name, or an obscure show over a known film.

### A search typed as an IMDb id is looked up as a film, then a show ([#2210](https://github.com/delicatematter/bowerbird/issues/2210))
**Chose:** with no Kind asked, an IMDb id costs one lookup through the film source and, when it does not know the id, one through the show source. A bare `tmdb:` number is a film.
**Over:** both lookups at once, which spends two calls on every id; one call that answers both Kinds, which only TMDB's `/find` has, and the default sources are two others.
**Because:** an IMDb id does not say its Kind, and films and shows can come from different sources. TMDB numbers films and shows apart, so a bare number names neither; Radarr reads `tmdb:` as a film. A TMDB link names its Kind and costs one lookup.
**Revisit if:** most ids typed are shows', so the film lookup is mostly a wasted call.

## Sources

Films come from `metadata.films` (`relay`, `tmdb` or `radarr_metadata`), shows from `metadata.shows` (`relay`, `tmdb` or `skyhook`); both default to the keyless `relay`. Under `skyhook`, shows are read from TheTVDB itself once `tvdb.api_key` names a Secret, else from Skyhook; a subscriber key also needs `tvdb.pin`. Bowerbird needs a TMDB key only while either choice is `tmdb`, and `onboarding_get`'s `metadata` says so while it is missing; the same goes for a `tvdb.api_key` whose Secret is not set.

| Field | TMDB | TheTVDB (shows) | Skyhook (shows) | Radarr's metadata service (films) |
| --- | --- | --- | --- | --- |
| Key | yes | yes, and a PIN for a subscriber key | no | no |
| Ids | TMDB, IMDb, TVDB | TVDB, plus TMDB and IMDb from `remoteIds` | TVDB, plus TMDB and IMDb when TheTVDB has them | TMDB, IMDb |
| Look up by | TMDB id; IMDb or TVDB via `find` | TVDB id; TMDB or IMDb via `/search/remoteid` | TVDB id; TMDB or IMDb via a `tmdb:`/`imdb:` search term | TMDB id; IMDb id |
| Name | yes | the English translation not marked `isAlias`, else its own | English | yes |
| Original name | yes | its own name, when an English one differs | absent | yes |
| Aliases | alternative titles | `aliases` and the English names marked `isAlias` | `alternativeTitles` (may be `null`) | `AlternativeTitles` |
| Poster | yes | `image` | TheTVDB artwork URL | TMDB image, sized to `w342` |
| Overview, genres | yes | yes; English overview where there is one; TheTVDB's genre names | yes; TheTVDB's genre names (`Anime`, `Talk Show`), so genre Tags differ from TMDB's | yes, TMDB's names |
| Rating | `vote_average` | absent (`score` is popularity) | `rating`, IMDb's score as text with IMDb's vote count | `MovieRatings.Tmdb` |
| Keywords | yes | absent | absent | yes |
| Studios | production companies / networks | the original network, else the latest | the one network | the one `Studio` |
| Countries | yes | `originalCountry`, alpha-3 mapped to alpha-2 | `originalCountry`, alpha-3 mapped to alpha-2 | absent |
| Original language | yes | ISO 639-2, mapped to 639-1 | ISO 639-2, either form, mapped to 639-1 in `language.rs` | yes |
| Show type | TMDB `type` | from genres, as Skyhook | from genres: `Talk Show`, `News`, `Mini-Series`, `Reality`, `Documentary`; scripted is never told | n/a |
| Episodes | TMDB's numbering | the aired order (`official`), English names, absolute numbers, each episode's id | TheTVDB's aired order, with its absolute numbers and each episode's id | n/a |
| Episode orders | absent | every other order its seasons name that lists an episode | absent | n/a |
| Film dates | earliest per release type, any country | n/a | n/a | the service's `InCinema`, `DigitalRelease`, `PhysicalRelease` |
| Collection | not read | n/a | n/a | not read |

Neither Skyhook nor Radarr's metadata service publishes terms for other apps. Bowerbird sends an honest user agent and keeps their rate limits and File caches. Radarr's metadata service gets a plain credit where TMDB's notice shows. Skyhook serves TheTVDB's data, so it reads as Skyhook (TheTVDB), with TheTVDB linked as TheTVDB asks; the credit, the summary and the Settings select use one name (#1892, #2225).

### A film's rating is TMDB's, from either film source
**Chose:** from Radarr's metadata service, `MovieRatings.Tmdb`; one `Rating` out of 10, no scale stored; no score with no votes.
**Over:** its IMDb score, better known; keeping every site's score.
**Because:** a film then scores the same under `metadata.films: tmdb` and `radarr_metadata`. Every built-in source that scores at all scores out of 10, and TMDB answers 0 for a film nobody voted on.
**Revisit if:** a source scoring on another scale is added.

### TheTVDB under `metadata.shows: skyhook`, picked by its key
**Chose:** no new choice in `metadata.shows`. While `tvdb.api_key` names a Secret, `Sources` asks TheTVDB where it would ask Skyhook; with none, Skyhook as before. A key whose Secret is missing makes TheTVDB unusable, as TMDB's does, rather than falling back.
**Over:** a `tvdb` value in `metadata.shows`.
**Because:** the project's ruling (#1720): add no switch the key alone can decide. Both read TheTVDB's data and aired order, so a Title read from one is refreshed from the other by season and number. A missing Secret is a mistake to show, not to hide behind another source.
**Revisit if:** Skyhook and TheTVDB number a show differently.

### TheTVDB's token is kept in memory and renewed on a refusal
**Chose:** one sign-in (`POST /login`, key and PIN) gives a bearer token, kept in memory with the key and PIN it came from. A changed key or PIN signs in again at the next call. A call refused with 401 or 403 drops the token, signs in again and asks once more. A refused sign-in is the source's refusal: `Watched` raises `metadata_unavailable` naming TheTVDB.
**Over:** signing in on every call; renewing on a timer from the token's month.
**Because:** the token lasts a month, and a refusal is the one sure sign it ran out. A sign-in counts against the rate limit like any call.
**Revisit if:** TheTVDB starts refusing tokens for reasons a new one does not fix.

### Episode orders live on the Title's row, not on `Title`
**Chose:** a show's other orders (`dvd`, `absolute`, `alternate`, `regional`, `alternate_dvd`, `alternate_two`, the API's `altdvd` and `alttwo`) are kept on its stored row, each episode by Episode id, and `title_get` serves them. Only the orders the show's seasons name are read: one call per page of 500 episodes. A match or refresh replaces them; a source that gives none keeps the last, and a rematch clears them ([choosing.md](choosing.md#readings-settled-in-1733)). Each Part keeps its Episode id from TheTVDB or Skyhook, cleared like its Absolute number when the source stops giving one.
**Over:** a field on `Title`; a table of its own; a column per order on each Part.
**Because:** every Event that holds a Title would copy a long show's orders whole. A table needs its own row in the kept-state fixture and a delete beside the Title's, for data only `title_get` and the next piece of #1518 read. The orders are TheTVDB's, joined by its ids, so nothing else needs them on a Part.
**Revisit if:** search or matching read the orders often enough that reading the row costs. Decide reads them with the Title it already reads, and Place with the Parts.

### Skyhook and Radarr's metadata service beside TMDB
**Chose:** two more `MetadataSource`s behind one dispatcher (`Sources`), chosen per Kind group in settings, mapped onto the same `TitleMetadata`; a field a source lacks stays absent. Each is wrapped in `Watched`, which raises one `metadata_unavailable` Warning when the source refuses or is down and closes it on its next answer. Settings that send no call to the source close it too (`Routing::follow`), at start and after each save.
**Over:** a TMDB key for every install; one source for both Kinds; filling missing fields from the other source.
**Because:** shows numbered as TheTVDB numbers them match most release names (Friends: 236 episodes to TMDB's 228), and neither source needs a key. Absent beats guessed: a Tag or a date from the wrong source misleads Decide.
**Revisit if:** either service asks apps other than Sonarr and Radarr to stop.

### The project's relay is the default ([#2590](https://github.com/delicatematter/bowerbird/issues/2590))
**Chose:** `relay` for films and for shows when settings name none, step 7 of the relay design (#2108); `radarr_metadata`, `skyhook` and `tmdb` stay choices. An install that set either key keeps it.
**Over:** `radarr_metadata` and `skyhook` by default, which leave a fresh install depending on Radarr's and Sonarr's services; `tmdb` by default, which refused every lookup on a fresh instance with no key (#866).
**Because:** features must work with Sonarr and Radarr gone, and the relay needs no key either. A relay that refuses or does not answer falls back only to an own key (#2502), never to Radarr's or Sonarr's service: an install with neither keeps its data and gets one `metadata_unavailable` Warning.
**Revisit if:** TMDB or TheTVDB revokes the project key, so the relay stops answering that Kind.

### The keyless sources' dates and genres taken as given
**Chose:** Radarr's metadata service dates are used as the service gives them, with no special case for a digital date equal to a TV date; Skyhook's TheTVDB genre names become genre Tags unmapped.
**Over:** correcting dates, or mapping genres onto TMDB's names.
**Because:** Radarr and Sonarr use them as given, and a mapping would be guesswork to keep up.
**Revisit if:** the Media path choice must work across sources.

### One rate-limit key per Metadata source; a 5xx pauses each
**Chose:** every Metadata source, TMDB included, calls under `RateLimitKey::Metadata(name)` and counts waits in one metric labeled by `source`. A 5xx pauses any of them as a 429 would (Retry-After if sent, else a minute).
**Over:** TMDB on its own key, where a 5xx came back as a plain error and the next call went at once.
**Because:** a source that fails with a 5xx is rarely back in the next second, and asking again only adds load; one rule means a new source picks no path and a dashboard asks one query.
**Revisit if:** TMDB 5xx turn out to be one-offs that a minute's pause makes worse than a retry.

### Switching sources keeps one Title
**Chose:** a Title is found by any shared id (TVDB, TMDB or IMDb, per Kind group), then by Kind, comparable name and year. A refresh from the new source adds the ids it brings and re-reads episodes by season and number: a held Part keeps its file where the number still exists; a held Part the new source does not list stays, with one `parts_unlisted` Warning per Title naming its episodes and counting their files. "No longer lists" is said only of a Part some earlier match or refresh listed; one a scan numbered as the source never did (a special it lacks, another numbering) reads "does not list". Answering `keep` marks those Parts so later refreshes stop asking.
**Over:** a second Title per source; deleting Parts the new source lacks; matching episodes by name.
**Because:** Wants, Jobs and files hang off Title and Part ids. Episode names differ in punctuation between sources ("2000" and "2,000" in Attack on Titan), so numbers are the only stable key.
**Revisit if:** a source renumbers a show whole (e.g. absolute-only anime), where numbers stop being comparable.

### A match or refresh that learns a held id merges the other Title in, or leaves the id off
**Chose:** when a match or refresh gives a Title an id another Title of its side holds, it merges that Title in (`want::merge_holders`, #1429): Parts, files, a person's Tags and ids it lacks. An adopted Title whose match names another Title merges into it under the same rule (#1539). The other's source may never give the id the adopted one holds, so no refresh would merge them. Merging could lose something when both Parts of an episode have file rows (a seasonless Part is that episode's when `merge_parts` would pair it, by air date or Absolute number, #1659), two of the other's Parts with file rows are one episode of ours (#1708), one is fetching while the other holds a file for it, the other has a Want, Job or Warning (other than a `not_merged`, which the merge closes), or a person chose for it (Profile, Locked, picked Media path, removed). Then a refresh leaves the id off and the next refresh tries again, and an adopted Title's match is refused. The Title a refresh leaves without the id gets one `not_merged` Warning naming the other and the reason (#1580). So does an adopted Title whose match is refused (#1614). It closes when a later match or refresh merges them or finds them no longer sharing an id, or when either is removed.
**Over:** writing the id anyway, which leaves two Titles with one id and refuses the other's match for good; a UNIQUE index on ids (`find_title` decides sameness, #570); leaving every merge to a person, with no operation to do it.
**Because:** a scan's folder-id Title and a Want's TMDB Title are the same show whenever the source learns its TVDB id after the first match. Its files should feed the Want, not wait under a Title that can never match. Two files on one Part, or two Wants, have no safe rule: which one an upgrade replaces is a person's call.
**Revisit if:** `not_merged` Warnings turn up often; then a person needs a way to join them.

### A save of `metadata`, `tmdb` or `tvdb` applies at the next call
**Chose:** all four sources are built at start, and `Sources` picks one by `metadata` and `tvdb.api_key` at each call; a call in flight finishes on its source. `Tmdb` reads `tmdb.api_key` at each call, `Tvdb` its key and PIN. A watcher in `Tmdb` gives a changed `tmdb.rate_limit` to `HttpClient::set_rate_limit`, which changes the limit in place: calls already made, today's quota included, still count, a call already waiting keeps its turn, and the next is spaced by the new limit. The adopted budget's cap follows at its next round and keeps what it holds.
**Over:** a fresh limiter, or a fresh budget, on each change.
**Because:** a fresh one grants a full burst and a new day's quota on every save, so frequent saves (an agent's) would add up to bursts at TMDB. A Tracker's Config change already works this way.
**Revisit if:** a lowered limit must also hold back calls already waiting.

### A source's Absolute numbers replace the count, whole
**Chose:** a Part stores the Absolute number its source gives. `AbsoluteNumbers` uses the stored numbers when any Part of the Title has one, and counts across seasons only when none has. A refresh clears the number on every Part the source does not number, listed or not.
**Over:** counting always; filling the gaps in a source's numbers with the count.
**Because:** the count is wrong wherever specials or split seasons shift it, and release names follow TheTVDB's numbers. A count beside source numbers would hand two Parts the same number.
**Revisit if:** a source gives numbers for only some regular episodes, leaving the rest unfindable by number.

### Source answers recorded once, by hand
**Chose:** 27 real calls (18 to Skyhook, 9 to Radarr's metadata service) made once with curl, one second apart, trimmed and stored under each crate's `tests/fixtures/recorded`, whose README names every call. Overviews, extra images and episode names are replaced as in TMDB's (#2425). Each crate's tests serve them back to its client.
**Over:** a recording test like TMDB's `record.rs`.
**Because:** neither service needs a key, and a recording test that runs again is a load on those services.
**Revisit if:** the clients start reading a field the trim drops.

### Recorded answers keep their shape, not their licensed text
**Chose:** keep the recorded files and rewrite the licensed text in them: overviews read "Made-up overview.", episodes are "Episode SxE", one poster is kept.
**Over:** deleting the recordings and writing every answer by hand.
**Because:** the shapes (air dates, specials, ids, numbering) are what the tests need and only real answers have them; the overviews, names and images are the source's licensed content in bulk, which the repository must not hold (#2425).
**Revisit if:** a test starts reading an overview, episode name or second image.

### A refresh of every show is a Task per show (#2690)
**Chose:** `title_refresh` with no `title_id` queues a `title.refresh` Task per show through the engine's `RefreshQueueOf`, leaving out a show whose Task waits, and answers how many it queued. Each Task reads the cache as the old loop did and ends Done or Failed with why. One Title is still refreshed in the call, past the cache. Old `shows_refreshed` Events still read; nothing logs a new one.
**Over:** one background loop ending in a `shows_refreshed` Event (#1537); a second call refused while it runs.
**Because:** a Task per show is counted in the bar, resumes after a restart, and keeps each failure on its own Task, which the Event only summed. It is not a run of the `title_refresh` Schedule: that refreshes only the shows that are due (#2726). The Schedule's refresh may run beside the Tasks, so a show can be looked up twice.
**Revisit if:** a caller needs each show's added Parts by call.

### A source's first call after a start is tried again
**Chose:** `Watched` tries a call that finds the source Unavailable again after 5, 10, 20 and 40 seconds (`START_WAITS`) until one call since the start has ended. Only then is it `metadata_unavailable`. Later calls try once. A refusal is an answer, so it is a Warning at once. A source that is `unusable`, like one with no key set, is tried once: waiting cannot fix it.
**Over:** a window of time after the start; tries for every call.
**Because:** at a host's start the network comes up a moment after Bowerbird, and the first `pace` raised a Warning that was no fault (#1739). Nothing marks the start but the first call. Mid-run, a source that does not answer is news, and the pacer tries again.
**Revisit if:** a person's add-dialog search, as a source's first call, waits on a source that is down: 75 seconds plus each try's own HTTP timeout.

### `relay` is one more Metadata source over the existing clients ([#2133](https://github.com/delicatematter/bowerbird/issues/2133), [#2502](https://github.com/delicatematter/bowerbird/issues/2502))
**Chose:** `metadata.films: relay` and `metadata.shows: relay` route to `Relay`, which holds a TMDB and a TheTVDB client for the one address in `relay.address` (`Tmdb::relayed`, `Tvdb::relayed`: no key, no sign-in). Its default is `PROJECT_RELAY`, the project's relay, and Reset puts it back. A refusal or no answer goes on to the own source for that Kind if its key is set: TMDB for films, TheTVDB for shows. The address is its own Rate limit. A failed connection pauses nothing. One `relay` File cache holds the answers, by URL, 24 hours as direct ones. An empty address makes `relay` `unusable`, like TMDB without a key.
**Over:** a list of addresses tried in order; the project's relay as a fallback behind an own one; a base-address setting on each source; TMDB as the own fallback for shows; refusing the save of `relay` with no address.
**Because:** a product decision. The relay answers in each upstream's own format, so the clients and their parsing are reused whole. TheTVDB keeps the episode numbering the relay gave. Settings are checked per section, and an unusable source already raises its Warning. A refused connection reaches no relay, and the pacer spaces the next lookup.
**Revisit if:** a relay that hangs makes every lookup wait its timeout.

### Every relay call names the version and a random install id ([#2567](https://github.com/delicatematter/bowerbird/issues/2567))
**Chose:** `bowerbird-version` and `bowerbird-install` headers on every call to a relay, `/about` included (`RelayAddress::marked`). `InstallId` is 16 random bytes in hex, made at the first start and kept in `install_id` in the state folder. A direct call carries neither. Settings > Metadata shows the id.
**Over:** a signed id per install with enrollment (#2134); the id in `User-Agent`; making the id at the first relay call.
**Because:** a product decision. The relay only counts installs, so nothing needs signing. `User-Agent` is the edge cache's `Vary`, and an id there would give every install its own copies. A first relay call runs inside an async call, where a file write would block; the start is sync.
**Revisit if:** the relay ever paces or refuses by the id.

### One Relay switch over the two sources; Rotate replaces the Install ID ([#2661](https://github.com/delicatematter/bowerbird/issues/2661))
**Chose:** Settings > Metadata draws one switch over `metadata.films` and `metadata.shows`: on when either is `relay`. On sets both to `relay` and shows `relay.address`; off sets films to `tmdb` and shows to `skyhook`, and shows the `tmdb.api_key` and `tvdb.api_key` boxes. Only the TMDB key can read as missing: shows fall back to Skyhook with no TheTVDB key. The two source settings stay as the only record; the page no longer draws them, `tmdb.rate_limit` or `tvdb.pin` (#2666). `install_rotate` makes a new id, keeps it in `install_id`, and every clone of `InstallId` reads it at once.
**Over:** a stored `relay` flag beside the two sources; a `tvdb` show source; Rotate that waits for a restart.
**Because:** the project asked for one switch, and a second flag would say the same thing twice. `skyhook` is the one show source that reads TheTVDB with a key. A restart would send the old id on the next relay calls.
**Revisit if:** a show source reads TheTVDB only, or a person needs a mixed pair of sources from the page.

### A relay's own refusal is told by its body ([#2152](https://github.com/delicatematter/bowerbird/issues/2152))
**Chose:** a relayed 4xx whose whole body is `{"error": "<reason>"}` is the relay refusing, `forbidden`: the own key is asked. The relay's own 404 `not_found` (#2303) is the Title's absence, not a refusal. Any other 4xx body is the upstream's, passed through. A refused path is asked again at each call.
**Over:** asking the relay for a marker header; remembering per address which upstream it does not serve.
**Because:** the relay already answers every refusal in that shape, and neither TMDB's nor TheTVDB's error body is one field alone. A refusal costs the relay no upstream call, and a relay's config can change under us. `forbidden` keeps the first call after a start from its retries: waiting does not fix a refusal.
**Revisit if:** an upstream answers a lone `error` field, or the refusals crowd a relay's client limit.

### An edge's page holds a relay address a day; a busy relay pauses one kind of call ([#2280](https://github.com/delicatematter/bowerbird/issues/2280))
**Chose:** a relayed 403 or 5xx whose body is neither the relay's refusal nor JSON (an HTML page, no body) came from an edge in front of it. The address, its `/about` included, is not asked for a day, `forbidden`; the page is never shown. An edge page with Retry-After is held all the same. A relay's 503 with Retry-After pauses only searches (a path under `/search`) or only lookups, at most 5 minutes. Any other 5xx pauses the address, as before. Relayed query parameters go out sorted by name.
**Over:** a Warning kind of its own; an address-wide pause of up to an hour for every 503; holding on any body that is not the relay's refusal.
**Because:** an edge that blocked one call blocks the next, and the relay cannot speak through it. An upstream's error passed through is JSON and says nothing about the address. The relay budgets searches apart (`search_budget`), so lookups go on. The edge caches by the literal URL.
**Revisit if:** an edge answers JSON, the relay budgets other calls apart, or a relay restart behind its own proxy (a bare 502) costs installs with no own key a day of metadata.

### One crate reads each upstream and holds the relay's format: JSON with gzip ([#2275](https://github.com/delicatematter/bowerbird/issues/2275), [#2517](https://github.com/delicatematter/bowerbird/issues/2517))
**Chose:** `bowerbird-upstream` holds TMDB's and TheTVDB's JSON mappings to `TitleMetadata` and the relay's answer format: `TitleMetadata`'s own JSON for a film or show, a list of `SearchRow` for a search, gzipped once by the relay. TMDB's and TheTVDB's search mappings build a `SearchRow` too, so a search answers alike direct and through the relay. An unknown field, show status, show type or episode order is skipped; an unknown kind is refused.
**Over:** protobuf (`title.proto`, `prost`, `protox`); a wire copy of `TitleMetadata`; serving every field of a search result.
**Because:** the project picked JSON with gzip: gzip takes back most of what protobuf saved, and one format has no schema, build step or dependency. A search row is what the search bar shows, the names the folder-name matcher reads and what ranking reads; the rest comes from the Title's lookup. Skipping unknown words lets an older install read a newer relay.
**Revisit if:** a long show's answer grows past what one request should carry, or a page needs a search-row field it does not have.

### The relay's model types live in a crate of their own ([#2301](https://github.com/delicatematter/bowerbird/issues/2301))
**Chose:** `bowerbird-metadata-types` holds `TitleMetadata` and what it holds, `Kind`, `ExternalIds`, `Language`, `date`, the name helpers the mappings call and `text_enum!`. `bowerbird-core` re-exports each at its old path. `bowerbird-upstream` depends on this crate, never on core. `JsonSchema` sits behind the crate's `schemars` feature, which core turns on.
**Over:** a `bowerbird-core` feature that drops its runtime half; a copy of the types in the relay.
**Because:** `bowerbird-upstream` went from 95 crates to 20: no tokio, schemars, metrics, tracing, sha1, sha2 or futures. Core's runtime parts (the plugin traits, `EventBus`, operations) run through most of its modules, so a feature would gate half the crate. One crate keeps one definition.
**Revisit if:** the mapping needs a type that holds an id, a Tag or anything else of core.

### A relay's config document is kept in its File cache and its pace in memory ([#2272](https://github.com/delicatematter/bowerbird/issues/2272))
**Chose:** `/about` is fetched outside the Rate limit and kept in the `relay` File cache; when the relay does not answer, the kept one holds. Its `per_day` and a 426 are held in memory.
**Over:** a store table for the document, the 426 mark and the day's count; the document under the Rate limit.
**Because:** the store is frozen, and the File cache already survives a restart for the 24 hours a document is worth keeping. The relay calls its pace what an honest client keeps, not a limit it enforces, so a restart granting a fresh day costs the relay nothing it refuses. A spent day must not hide a new `min_version`.
**Revisit if:** the relay enforces `per_day`.

### A TheTVDB slug is read by the show source, one call, before the number path ([#2217](https://github.com/delicatematter/bowerbird/issues/2217))
**Chose:** `MetadataSource::tvdb_id_by_slug` turns the slug into TheTVDB's number: TheTVDB, keyed or through the relay, at `/series/slug/{slug}`; Skyhook by one search of the slug's words, kept only when a result's `slug` is exactly it. Then the search goes on as for a number link. A held show costs that one call; TMDB reads no slug and finds nothing.
**Over:** storing each Title's slug; a name search shown as the answer; slugs for TheTVDB with a key only.
**Because:** the store is frozen and old Titles hold no slug. TheTVDB slugs are unique, so an exact match never takes a namesake. Most instances read shows from Skyhook, which has no slug lookup.
**Revisit if:** Skyhook's search misses shows by their slug's words, the relay's own format (#2275) drops TheTVDB's paths, or Titles come to store the slug.

### A relay's own paths are asked where its document lists them, per Kind ([#2303](https://github.com/delicatematter/bowerbird/issues/2303))
**Chose:** `RelayFormat` asks the relay's own paths and decodes with `bowerbird_upstream::relay`. An address is asked them for films when its `/about` lists every own prefix for films, and for shows likewise; else the pass-through clients answer, as before. An id no own path takes (a film with only a TheTVDB id) and a TheTVDB slug go through. An answer that does not decode is `unavailable` and never enters the File cache.
**Over:** a setting or a version check to pick the format; one switch for both Kinds; the relay's `serves` field.
**Because:** the document is what the relay says it serves, and it changes under us; a relay with TheTVDB switched off still serves films its own way. One show refresh drops from 6 calls and 8,932 bytes of JSON to 1 call and 414 gzip bytes on the made-up fixture.
**Revisit if:** the relay drops the pass-through paths, or serves a slug path of its own.

### A Title's ids are each looked up alone after the whole set finds nothing ([#2815](https://github.com/delicatematter/bowerbird/issues/2815))
**Chose:** the lookup with every id first, then each id alone, the first's id among them.
**Over:** asking each source which id it reads and skipping that one.
**Because:** each source reads one id of its own choosing: the relay reads a film's TMDB id, TMDB its TMDB id, TheTVDB its TheTVDB id. The repeat costs one call per No match try, which backs off to one a day. TMDB no longer has the case's TMDB id, as a film or a show.
**Revisit if:** a source's Rate limit is spent on No match tries.

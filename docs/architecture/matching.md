# Matching

Matching decides which film or show at the metadata source a title is. Everything after it trusts that choice: dates, episodes, searches, and the files that join the title. Read this before you change how a search is ranked, how a scan's folder finds its show, how a match is changed, or how two titles become one. A wrong match puts files on the wrong show, so an unclear result asks a person.

Where the answers come from is in [metadata.md](metadata.md). How a release is matched to a title is in [choosing.md](choosing.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/matching-dark.svg">
  <img src="../diagrams/matching-light.svg" alt="A title with an id is looked up by it and matched. Without one, its name is searched. A result with exactly its name and year matches; of several, the files on disk decide, else the source's first is taken. When none is exact, an alias, a suffix or a year one off gives a near match: it matches when it is alone, or alone fits the files, and otherwise a person picks. When nothing agrees, an adopted title is searched once more by its files' name. If that finds nothing, it is tried again later.">
</picture>

A title gets here in one of two ways: a person asked for it, or an import made it from a folder. Both use the same ranking. An adopted title also has files, and what they say can settle a tie or overrule a weak match.

## The ranking

### One ordered list decides which result a title gets
**Chose:** the first rule that settles it wins (`pick`, `find`, `find_adopted`).

1. A title with an id, such as one in its folder's name, is looked up by it and never searched.
2. A result with exactly the title's name or original name, and its year, is taken. A show with no year needs only the name.
3. Of several such, the only one that lists every episode on disk wins. Otherwise the source's first is taken.
4. Only when no result is exact: the name without the source's trailing year or country ("Copper Street (2009)"), or an alias, with the right year. A show with no year keeps such namesakes beside an exact one. When nothing agrees and the source's search lists no aliases (TMDB, the relay), up to 8 results of the year are looked up for theirs.
5. Only when nothing has the year: a year one off.
6. Of several from rules 4 and 5, the only one that lists every episode on disk wins, with at most 8 looked up. Otherwise a person picks.
7. A single result from rules 4 and 5 is a near match. For an adopted title, its files outrank it:
   - When the files give another name, that name is searched. An exact match there wins. A different near match there makes it a question.
   - A near match that lacks an episode on disk is a question. The exception: it lacks at most 1 in 50 of them, all in seasons after its last. Those get the `parts_unlisted` warning.
8. When nothing agrees, the files' name is searched once by this same list.

Specials never rule a show out, because sources number them too differently.
**Over:** an alias or suffix as the equal of an exact name; a limit of 3 lookups; taking a near match the files contradict.
**Because:** weak evidence counts only when strong evidence is absent, and a wrong title is worse than a question. Each rule answers a real failure:
- An alias tied with an exact name, or a suffix match beat the files' name.
- A show's files landed on its older namesake.
- A long show was a question because the source files its newest season as a separate show. A true namesake lacks episodes inside its seasons, or many more of them.
- TMDB finds a film by an alternative title but does not say so in its answer.

A lookup is one call, and 8 covers a show listed in half a dozen countries.
**Revisit if:** this list ranks a right result below a wrong one. Then change the list; do not add a rule beside it.

### An exact tie takes the source's first
**Chose:** `title_refresh` and the worker share this rule (`bowerbird_metadata::pick`). The title keeps `namesakes`, its place among those with its name and year; any but the first gets its id in its folder's name. A looser tie sets `needs_pick`, and the worker stops trying until `title_update` gets an id, or `title_create` asks again with an id it lacked.
**Over:** asking at every exact tie; letting the source's order break loose ties too.
**Because:** an import would leave many folders waiting on exact ties, and a source lists the best known first. The original name counts because TMDB searches it too.
**Revisit if:** the first of an exact tie is often wrong.

### A long name that finds nothing is asked again by its start
**Chose:** every search by name (`by_name::search`) that finds nothing asks once more, with the name cut before its first " with ", ": " or " - ". The answers are ranked against the whole name.
**Over:** cutting at "and" or "&"; trying shorter and shorter names.
**Because:** a source can miss "\<Name> with \<Host>" whole and find it by "\<Name>". "and" and "&" join names ("Salt & Pepper"), so a cut there finds another show. Ranking against the whole name means a wider answer makes nothing fit better.
**Revisit if:** names keep being missed for another joining word.

### Each id is looked up alone after the whole set finds nothing
**Chose:** one lookup with every id, then one per id, the first's id among them.
**Over:** asking each source which id it reads, and skipping that one.
**Because:** a source reads one id of its own choosing, and may have dropped it while it still knows another. The repeat costs one call per try, and tries back off to one a day.
**Revisit if:** these tries spend a source's rate limit.

## Titles a person asked for

### A want matched by id costs one more search
**Chose:** after a lookup by id, `find_for_want` searches the found name and year once, to place the title among its namesakes. An adopted title skips this, except one a folder id created (`named_by_folder`). No file joins that one by name until it is placed.
**Over:** assuming the name is not shared; searching when the folder is made; searching for every adopted title.
**Because:** the page passes ids, so a lookup alone never sees a namesake. The less known of two would get the plain folder that belongs to the other. Other adopted titles already have a folder.
**Revisit if:** many wants arrive at once, as in an import, and the extra search spends the rate limit.

### A new want on a matched title keeps its match
**Chose:** the new want is written as matched when the title is filled (`metadata_at`) and its stored parts list all the scope can take now (`scope_listed`). Otherwise the worker matches it again.
**Over:** matching every new want again.
**Because:** a second match replaced the poster, genre and tags when the person asked only for an episode. The stored list can be old, though: a finished want with `future` off is never refreshed. An ask for a season the list lacks, or for whole seasons with `future` off, needs the source's current list.
**Revisit if:** those matches still replace what people chose to keep. Then look the show up and take only its parts.

## Titles an import made

### The worker matches an adopted title as it would a want
**Chose:** the worker takes each adopted title with no want and no metadata, oldest first, with the backoff wants have (`find_for_adopted`). `needs_pick` and match attempts are kept per title, so both kinds share them. `title_refresh` takes the same step. `metadata_at` marks a title as filled, because ids alone can come from a container or an `.nfo` file.
**Over:** a want per adopted title before its match; a second flag and attempt table; looking up during the scan.
**Because:** films on disk should get tags, ids and posters without asking (BEHAVIORS.md 8.6), but hundreds at once must not flood the source (7.4). Each waits in [its task](tasks.md#a-title-not-matched-yet-has-one-titlelookup-task), at [one a second](metadata.md#lookups-nobody-waits-for-go-one-a-second).
**Revisit if:** many adopted titles need a pick, so a person needs a queue.

### The folder's name is tried before the files' name
**Chose:** the files' name (`files_name`) is searched only when the folder's name finds nothing or a near match, and only when it differs. When the files give several names and the folder's found nothing, a person picks, and the reason lists the names.
**Over:** the files' name first; the most common name among files that disagree; searching every name.
**Because:** Sonarr and Radarr named most folders from the source, so the folder is right far more often. A working name (`Night Raid 2 ()`) or a dropped "The" still left whole shows unmatched. In a folder that holds two shows, either name puts one show's files on the wrong title.
**Revisit if:** many titles need a pick because one stray file disagrees.

### The metadata crate writes `match_attempt`
**Chose:** `bowerbird_metadata::record_attempt` writes the engine's table. Reading, clearing and the table itself stay in the engine.
**Over:** the writer in the engine.
**Because:** `title_refresh` records misses too, and the engine depends on metadata, not the reverse. A manual refresh that misses counts as a try, so it lengthens the worker's backoff.
**Revisit if:** the backoff should count only the worker's tries.

## Changing a match

### A wrong match is changed by picking again
**Chose:** `title_update` with `match_ids` on a matched title moves it to that entry in place (`want::rematch`).
- Parts are read against the new entry by season and number, so files stay on their parts. A held part the entry does not list gets `parts_unlisted`; an empty one is skipped.
- The want, profile, media path and folder stay.
- It is refused while a part is searching, downloading or processing.
- The want's `matched_at` moves to the change, so searches for the old entry stop counting.

**Over:** a new operation; removing the title and adopting its files again; renaming the folder.
**Because:** removing loses the want and the profile. `title_update` matches an unmatched title too, so the page and agents use one call. Moving a show's files is a risk for a cosmetic gain. A running job was judged against the old entry.
**Revisit if:** a wrong folder name misleads a media server.

### A match that learns a held id merges the other title in, or leaves the id off
**Chose:** when a match or refresh gives a title an id another title holds, it takes that title in: parts, files, a person's tags and ids it lacks (`want::merge_holders`). An adopted title whose match names another title joins it by the same rule.

The merge is refused when it could lose something:

| The other title | |
| --- | --- |
| is another title by its ids | the two hold different ids at one source |
| has a want, a job or a warning | its own `not_merged` does not count |
| has something a person chose | a profile, Locked, a picked media path, or removed |
| has a file for an episode we hold too, or are fetching | an episode without a season is paired by air date or absolute number |
| has files on two parts that are one episode of ours | both files would fall on one part |

After a refusal, a refresh leaves the id off and the next one tries again; an adopted title's match is refused. The title gets one `not_merged` warning that names the other and the reason. It closes when the two merge, no longer share an id, or one is removed.
**Over:** writing the id anyway, which leaves two titles with one id; a UNIQUE index on ids; leaving every merge to a person.
**Because:** an import's title and another one are the same show once the source learns the missing id, and its files should fill the want. Two files on one part, or two wants, have no safe rule, so a person decides.
**Revisit if:** `not_merged` warnings turn up often. Then a person needs a way to join two titles.

## The search box

### Search ranks the better known by its votes
**Chose:** one order for every search answer, films and shows together (`SearchOrder` in `local.rs`): how well the name fits, the asked year, a title Bowerbird has, then more votes. Votes are compared as counted. When any result holds the typed name, results that do not are left out. The local answer breaks every last tie by name, year and id.
**Over:** TMDB's `popularity`; the source's order; taking turns between films and shows.
**Because:** a short film ranked above the famous film of its name and year, and Enter took it. `popularity` changes daily and only TMDB has it. Taking turns put an obscure film above a famous show. Without a full order, ties followed a hash order that changed between calls.
**Revisit if:** one source counts so few votes that a known show ranks under a film few have heard of.

### A show at TheTVDB stands in 500 votes per language it is named in
**Chose:** TheTVDB counts no votes. Its answers list the languages a show is named in, kept as `TitleFacts::name_languages`, and `SearchOrder` reads 500 votes for each when `votes` is absent. With neither, it reads zero.
**Over:** zero, which puts every such show under every rated film of its name; TheTVDB's `score`, which costs a call per show; writing the stand-in into `votes`, which would be served as people who rated.
**Because:** the more widely a show is watched, the more languages its name is translated into, and the answer already holds them. A famous show has dozens of languages and a famous film tens of thousands of votes. An obscure show has one or two and an obscure film a few dozen.
**Revisit if:** a known show still ranks under an obscure film of its name, or the reverse.

### Local search ranks title rows and recent answers in memory
**Chose:** `metadata_search` with `local: true` ranks every title row and the searched cache: the sources' search answers that have a TMDB id, up to 5,000 for 24 hours. The whole name ranks first, then the start of the name, then the start of a later word; aliases count. Each title appears once, and a title row wins over a search answer.
**Over:** a table in SQLite; the file cache, which is keyed by URL; SQL `LIKE`, which cannot see `Spider-Man` in `spiderman`.
**Because:** ranking by comparable names needs every name in Rust anyway, and hundreds of titles rank in a few milliseconds. SQLite holds state, never cache.
**Revisit if:** a library grows past tens of thousands of titles. Then store the comparable forms.

### An IMDb id is looked up as a film, then as a show
**Chose:** with no kind asked, an IMDb id asks the film source, and the show source only when that does not know it. A bare `tmdb:` number is a film. A TMDB link names its kind and costs one lookup.
**Over:** both lookups at once; TMDB's `/find`, which answers both kinds but only for TMDB.
**Because:** an IMDb id does not say its kind, and films and shows can come from different sources. TMDB numbers films and shows apart.
**Revisit if:** most ids typed are shows'.

### A TheTVDB link's slug costs one call
**Chose:** `MetadataSource::tvdb_id_by_slug` asks TheTVDB, with a key or through the relay, for the slug's number. The search then goes on as for a number. TMDB reads no slug and finds nothing.
**Over:** storing each title's slug; searching by name instead.
**Because:** the store is frozen, and older titles hold no slug. Slugs are unique, so this never takes a namesake.
**Revisit if:** the relay drops TheTVDB's paths, or titles come to store the slug.

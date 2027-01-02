# Searching

This doc exists so that Bowerbird finds what is wanted while it asks each tracker as little as it can. Read it before you change when a search starts, what it asks, how a feed is read, or how a search's answer is kept. Without it, the likely mistakes are a change that asks every tracker for every part, and one that loses a release a feed shows only once.

What happens to a job after its search is in [engine.md](engine.md). The timers a person can change are in [schedules.md](schedules.md). A tracker's own limits are in [trackers.md](trackers.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/searching-dark.svg">
  <img src="../diagrams/searching-light.svg" alt="Three things find releases. A feed is read every 15 minutes, and what it finds waits so something better can appear. An ask or a newly missing part searches at once. An added tracker, or a feed gap, queues one search a minute for what is missing. Searches wait in line at each tracker, one at a time, and choose at once. Decide then takes the best release or none.">
</picture>

A release reaches a job in one of three ways:

1. **A feed** brings each new release once, at one request per poll. This is the main way.
2. **An ask, or a part that just became missing,** is searched once, at once.
3. **An added tracker, or a feed gap,** starts one staggered search of what is missing, on that tracker alone.

No timer searches for what is missing, and none looks for a better file but the `search_again` schedule (BEHAVIORS.md 5.47). Release dates start no search, except that a part becomes missing on the day it is out.

## When a search starts

### Follow feeds; search on add
**Chose:** a part is searched once when it becomes missing, or when its title takes a new profile. After that a feed brings it, or a search a person or an agent starts. No timer searches, and neither a failed search nor a failed feed poll starts one. A tracker that gave no answer is the exception: its part of the search waits for it ([trackers.md](trackers.md)).

A tracker whose feed is off is not monitored. Only an ask and a part's first search reach it. Every other job is `followed_only` and leaves it out.
**Over:** a search every 15 minutes over everything missing, each part once a day; a daily search while a feed fails; a wait that grows with a part's age; a separate timer for upgrades.
**Because:** a feed sees every new release at one request per poll. Searching on a timer costs a request per part, day after day, and still misses what appears between searches. The two cases a feed cannot cover, a new tracker's old releases and a gap of 2 hours or more, get [one search each](#what-is-missing-is-searched-once-staggered). A person who switches a feed off wants the site left alone.
**Revisit if:** parts stay missing for months while a tracker holds a release of them.

### Only a want looks for better, by its feeds or an ask
**Chose:** what may bring a better copy of a held file depends on its title's want:

| Want | Feed | An ask |
|---|---|---|
| open or done | yes | yes |
| canceled, or none | no | no |

An ask is a search by hand, a new profile, Locked turned off, or a `title_create` that reopens the want or brings a canceled one back already done.

A feed and an ask may replace the same files, by the same points (`replaceable`, then `decide`). Wanting better is not asked, and neither is where the search started.

A locked title gets no upgrade (BEHAVIORS.md 2.10). An upgrade running when Locked is set stops, unless it is a pick.
**Over:** a search that takes only files that want better, so one release replaced a file from a feed and not from a search; a timer that searches an open want's files that want better and a done one's off target; upgrading every held file whose title has a profile, want or not; never upgrading a done want.
**Because:** a search costs tracker requests, and a large library's files want better for months. So nothing is searched for them unless somebody asks. A done film should still get the 4K that comes out years later, and a feed is read anyway, so that costs no request. An ask is the sign that it is wanted now, and with the feed off nothing else would bring it.
**Revisit if:** done wants make the feed's matching slow.

### What an import or a scan finds missing starts no search
**Chose:** an import and a scan start no search, but for [what shadow takes over after setup](#what-shadow-takes-over-after-setup-is-searched-at-once). A part either finds missing carries `PartRecord::found_missing_at`, and pacing reads it as searched then (`SearchClock::searched`). So it waits for a feed, or for the next staggered search. An ask or a new scope searches it at once. An episode that comes out later is searched at once, as any is.
**Over:** the once-a-minute start of a part never searched, which searched a whole imported library within hours; a queued search per adopted title; a flag on the want alone, which its later episodes would wait for too.
**Because:** a first import can bring in thousands of titles, and no person asked for their downloads. Read as a search, the stamp needs no second clock.
**Revisit if:** people expect a small import to search by itself.

### What shadow takes over after setup is searched at once
**Chose:** a want that the Compare poller's import makes counts as asked for (`want::ask_imported`), once setup has ended and an earlier import read the source whole. Its missing parts are marked `asked`, or its match marks them (`WantRecord::import_asked`). An import by hand, the first import of a source and a want that an import widens search nothing.
**Over:** waiting for a feed; a search for every import in shadow.
**Because:** the source searches a new title at once. Bowerbird's choice came hours later from a feed, and Compare showed it as late. The first import still brings in a whole library, so it stays silent. The cost: a source that gained many titles while Bowerbird was off has them all searched, as fast as each tracker's limits let.
**Revisit if:** such a catch-up takes too much of a tracker's quota.

### A change of many titles asks before it searches
**Chose:** `task_add` and a tuner's `settings_save` take `search`, off when left out. The organizer and the tuner send their preview's switch, on when it opens. Off, a task is stored `unsearched`: it makes its change and starts nothing, and a Replace leaves its part to the feeds. A plan counts the searches either way. A call by a token with `search` is refused. A call on one title (`title_update`, `title_search`) still searches by itself.
**Over:** always searching; a setting; hiding `task_add` from agents, which also queue changes that search nothing.
**Because:** one press can replace terabytes, so a person accepts that churn each time.

### A new profile searches at once; it is the want's
**Chose:** a new profile comes from `title_update` or a repeated `title_create`. It does two things at once:

- choosing jobs are judged again and choose
- missing parts and held files are searched, every season of a show

`title_update` refuses a profile for a title with no want and no file, and names `title_create`. Turning Locked off searches at once too, but only for held files: Locked never stopped the search for what is missing (BEHAVIORS.md 2.10).
A season turned on searches that season alone, its held files too. A film turned on does the same. A repeated `title_create` that brings parts into a done want searches those, not the files it holds.
**Over:** leaving held files to the feeds; a profile on a title nobody asked for.
**Because:** changing the profile is asking (BEHAVIORS.md 2.8). A title has one want for life, so its profile is that want's. One path judges and searches: a repeated `title_create` reaches the engine through `want::AskAgainOf`, which it gives the store area at startup.
**Revisit if:** a title nobody asked for should still be upgraded.

### An ask searches what it brings into the scope at once
**Chose:** a part that an ask moves to `missing` is marked `PartRecord::asked`. The asks are `title_create`, `title_update` and [shadow's import of a new title](#what-shadow-takes-over-after-setup-is-searched-at-once). When the title is not matched yet, its match marks what it finds missing, unless an import that asks for nothing made the want. The worker searches a marked part in its next round, whatever its jobs say. The next search job to start for it clears the mark, and so does a pick or a cancel of its download. Parts already in the scope are left alone.
**Over:** comparing the ask's time with the last job's; a list of asked parts in memory.
**Because:** jobs are stamped by the wall clock, so within one second a comparison either misses the ask or searches again and again. A list in memory is lost at a restart. The mark goes when a job starts, not when it searches, so a job that fails at once is still one try per ask. A feed's job does not clear it, since it judges only what the feed offered.
**Revisit if:** something other than an ask should search a part at once.

### Starts are spaced, not queued
**Chose:** the worker starts at most one search a minute for parts never searched that nobody asked for, such as an episode that just came out. An asked part starts at once and spends no turn of the others. The rate limit of each tracker holds both.
**Over:** one spacing for all, which made the third film a person asked for wait two minutes; starting every due part at once.
**Because:** a day's new episodes would otherwise burst at every tracker, and queued requests hold jobs in `searching`. A person waits for what they asked for.
**Revisit if:** one spacing is wrong for every tracker.

## What is missing is searched once, staggered

### An added tracker or a gap queues it
**Chose:** two things queue one search of everything missing, on their own tracker alone (`Engine::missing_searches`):

- the first good poll of a tracker's feed, so the first tracker at setup too
- a [gap](trackers.md#a-feed-is-paged-back-to-a-cursor) that missed 2 hours or more (`GAP_SEARCHED_FROM`), at most once a day per tracker (`FeedRow::missing_searched_at`)

The searches are `title.search_missing` tasks, queued in the transaction that stores the poll. Each has a `not_before` a minute after the one before it, starting after any still queued ([tasks.md](tasks.md)). It asks only for what is missing when its turn comes; a pack it finds may still better held episodes. A tracker added while such tasks wait joins those of the same parts. A tracker whose feed is off queues nothing.
**Over:** a timer over everything missing; starting them all at once; a list in memory; a guard against a suspiciously large number.
**Because:** a feed shows only what is new, so a new tracker's older releases, and what a gap skipped, would never be seen. Those are the only two cases, so one pass covers them. In the queue, the searches survive a restart, show on every page and can be canceled. A site that posts more than 20 pages between every two polls would otherwise start a pass every 15 minutes: hence once a day. A gap under 2 hours is accepted.
**Revisit if:** gaps are so common that a daily pass costs a tracker real calls.

### A season missing more than one episode is one search
**Chose:** a season with more than one episode missing is asked for once, one with a single episode missing by that episode. A search a person asks for, and a new profile, group the same way, held episodes too. What a season search leaves waits for a feed or an ask. Specials and shows searched by air date are asked one episode at a time.
**Over:** one search per episode; searching each episode a season search left, alone, afterwards.
**Because:** a show missing 400 episodes in 20 seasons is 20 calls per tracker, not 400. Most adapters' season search also lists single episodes: UNIT3D's and Torznab's filter by season, NexusPHP's reads `S02` anywhere in the name.
**Revisit if:** a tracker's season search leaves its single episodes out. Where a site searches by free text, what `S02` finds is up to it.

## How a search asks

### Searches wait per tracker, off the round
**Chose:** the round starts a job's search in a task of its own (`Engine::search_apart`) and goes on. The task wakes the worker when it ends, and that round writes the outcome after [checking that nothing moved](engine.md#a-choice-judged-from-old-facts-is-dropped-at-the-write).

- A job asks all its trackers at once, and each tracker's queries in turn (`Asking::ask`).
- Each call waits in [its tracker's line](trackers.md#one-search-at-a-time-waits-at-a-tracker) (`TrackerLines`).
- A job that stops drops its search, which gives up its turn.
- Judging what a feed offered can ask for a file list, so it goes beside the round too.
- Choose asks outside the lines, because a person is waiting.

**Over:** the round waiting for each search; trackers asked in turn; one line for all trackers.
**Because:** when the round waited, one slow tracker held every other job's searches, download polls and feed matches.

A search that a tracker's limits hold back [waits as a task](trackers.md#a-search-held-back-by-limits-waits-as-a-task).
**Revisit if:** a tracker allows calls so fast that one search at a time leaves its pace unused.

### Links wait per tracker, off the round
**Chose:** everything that asks a tracker for a release's link does it beside the round (`Beside`), after its turn in that tracker's line for links (`Engine::link_turn`): a job's `fetch`, a cross-seed, a file list. The task wakes the worker, and that round checks the job again and adds what came to the client. The feeds are polled side by side, and judged together once all have answered.

- An add to the client stays in the round, one after another.
- A link that brought no download is asked for again after the poll interval at the earliest, however often the worker is woken. A try that counts as failed [waits longer](trackers.md#a-release-is-refused-for-its-link-on-its-tracker-alone).
- Choose reads file lists outside the line, because a person is waiting.

**Over:** one line for searches and links; each feed judged as it answers; storing the link.
**Because:** a tracker that hangs held every other tracker's downloads. In one line, a paced search would hold back a release already chosen. Judged apart, the first feed to answer would win over a better release on the next. A stored link would hold a passkey, and asking again after a restart costs one call.
**Revisit if:** one slow feed holds back what the others brought too often.

### An anime season is searched as the whole show
**Chose:** a season job of a show tagged `anime` asks with no season: by id where the tracker takes one, else by name. Decide and the matcher match its releases and files to parts by absolute number.
**Over:** asking for `S01`, as other shows do; searching each episode by its absolute number.
**Because:** anime batches are named like `(01-12)`, so an `S01` search misses them. One search per episode costs a season's worth of quota and still misses the batch.
**Revisit if:** a long show's search returns so many releases that the season's fall past the pages read.

### An anime not found is asked once more by its other name
**Chose:** while no release found holds the parts, a tracker is asked once more by `Title::other_name`, with no id. That is the first name in the original language, else the first alias the source tags with no language. For one episode it comes after `SxxEyy` and before another order's numbers.
**Over:** a request for every alias; the first alias alone; asking both names at once.
**Because:** sites list an anime by its English name or by the one in its original language. An id finds it only on a tracker whose rows carry the id. The first alias is often an abbreviation, such as `SNK`. A season costs one request where the first answer holds it, and two where it does not.
**Revisit if:** seasons stay missing that a tracker lists by a third name.

### One anime episode: absolute number first, `SxxEyy` only if needed
**Chose:** a job for one episode of a show tagged `anime` asks each tracker by its absolute number. It asks that tracker again as `SxxEyy` only when no release found holds the episode (`decide::held`).
**Over:** always asking both ways; asking again only when the first search found nothing at all.
**Because:** a tracker names an episode one way or the other, so always asking both doubles the quota spent. Finding something is not finding the episode: a substring search for `05` also matches `S01E05`, and full-text search drops words shorter than its minimum (MySQL's `ft_min_word_len` is 4).
**Revisit if:** a tracker's first answer holds the episode only as a pack that loses to a single.

### An episode no tracker names is asked as its season
**Chose:** a job for one episode of a `Numbering::Seasons` show asks each tracker for `SxxEyy`. A tracker that answers with no release is asked once more for `Sxx`, after any other order's numbers. What it finds is judged as any answer is (BEHAVIORS.md 4.4, 4.5).
**Over:** asking again while nothing found holds the episode, as for anime; never asking the season for one episode.
**Because:** some trackers drop the single episodes once a pack is out. The want then read Nothing found, though the pack was there.
**Revisit if:** a tracker answers an episode search with unrelated releases while it holds the episode only in a pack.

### A season asked lately is not asked again for one episode
**Chose:** the `Sxx` call is skipped at a tracker that answered that season of the title in the last day, by its stored search steps (`job::season_asked`).
**Over:** a record of its own of the seasons asked.
**Because:** the steps already name each tracker that answered, so one that failed the season search still gets its call. A season asked by any job counts, and nothing new is stored. A job loses the parts its release left out (`job_part`), so the match goes by title and season.
**Revisit if:** a season job whose release held one part, which reads as an episode search, repeats `Sxx` calls often enough to show in the hourly cap.

## What a feed brings

### Only a feed's find waits; a search chooses at once
**Chose:** a job whose releases a feed offered (`JobRow::fed`) waits before it chooses, so that something better can appear. It waits at `decide` until `job.choose_at`: the first better release's publish time plus `scoring.wait_for_better`. Meanwhile:

- it keeps every acceptable release in `collected_release` and searches no more
- the feed hands it what else appears for its parts, and may move `choose_at` earlier, never later
- at `choose_at` it chooses from what it collected, and the rows go

Every other job chooses at once. Two things end a wait early. A search by hand (`job::ask`) makes the job search the trackers and choose among that, the feed's releases and what it collected. A new profile judges what was collected again and chooses. A staggered search skips parts a running job holds, so it never ends one. A season pack another job takes [still takes a waiting episode](engine.md#a-full-season-wins-but-never-for-one-missing-episode).
**Over:** counting the wait from the publish time whatever found the release; a stored flag for an ask.
**Because:** asking is the sign that it is wanted now, and only a feed's find is not urgent. The wait is stored, so a restart keeps it. A second search would cost tracker calls for what the feed already brought.

At most 100 rows per part are kept, the best by `decide`'s rank. A sweep each round drops rows no choosing job holds. Pruning and the want page read `full_season` from the name, and `decide` ranks again at `choose_at`.
**Revisit if:** a feed that misses releases leaves a choosing job with less than a search would find.

### A feed match is a job that judges what the feed offered
**Chose:** a `follow` pass reads every feed. Then it judges all their new releases together, against every title each one names (by `title::comparable`, over name and aliases). Where `decide` accepts one, a job starts with the accepted releases stored on it (`job.offered`), and its search step judges those instead of asking the trackers. The column is cleared once a release is chosen, so a refusal searches for real.

Releases for different parts of one title start a job each. The best release's parts get a job with every accepted release that holds any of them, and the rest go round again. So a release with two episodes shares its job with the singles of either.

A later pass may bring a release for parts a job already holds. Where it goes depends on the job:

| The job | The release joins |
|---|---|
| started by a feed, not judged yet | `job.offered`; a worker that read `offered` before judges again |
| yet to search (`JobRow::unsearched`) | `job.from_feed`, judged with what the search finds |
| choosing | what it collected |
| past choosing (`fetch`, `process`, `place`) | its `alternatives` (next entry) |
| ended between the pass's read and its write | no job; those parts wait for the next release or an ask |

**Over:** grabbing at the poll, outside a job; a search per match; judging each feed as it is read.
**Because:** one path, `decide` in a job, picks and explains every grab. Judging at the poll keeps a feed full of rejects from starting a job each. Judged one feed at a time, the second feed's releases reached no job, because the first feed's job was not choosing yet. The cost of judging together: one failed judgment leaves every feed of the pass for the next.

A feed shows a release once, so dropping one can lose it for good. That is why an ask moves a waiting job's `offered` into `from_feed`: a tracker's search often does not list a new release yet, and left in `offered` it would turn the search into judging that one release.
**Revisit if:** offered releases go stale before the job reaches `fetch`, like while it waits on the rate limit.

### A placed job's alternatives are judged as a feed's releases
**Chose:** a job that places keeps its `alternatives` on the ended record. The next round judges them against what is now held, as a feed's new releases, then clears them. One still better starts a feed's job, which waits `wait_for_better` from its publish time. Every round looks for them, so a restart in between loses nothing.

The list holds the best 20 (`job::ALTERNATIVES_KEPT`). A feed's release that arrives during the download is ranked with the kept ones, and the worst goes. A job that takes a part from another gets that job's feed releases unjudged (`job::apply`), even past 20, until the next offer ranks the list.
**Over:** judging them in memory right after the placing; letting the feed see them again; turning a release away when the list is full; judging a taken job's releases inside `job::apply`.
**Because:** a feed marks a release seen once a job takes it, and a better copy often comes minutes after the first. A popular episode's search fills the list, so turning newcomers away lost the better copy for good. They are not kept as feed rejects, since `decide` accepted them and some came from a search. `apply` runs in a store transaction with no profile or tracker points to rank by.
**Revisit if:** ranking the list shows in a feed poll's time.

### A feed release for an unlisted episode looks its show up again
**Chose:** a feed may name a season or episode its show's title does not list, but its scope would take. Before the pass judges, that show is refreshed at once, past the file cache, unless it was refreshed in the last hour (`want::looked_up_at`, stored with the title, failed lookups too). The lookup runs inside `past_the_cache`, a task-local that the metadata sources' client reads. It waits for no background task. What the source still lacks is kept as a `not_listed` feed reject, ahead of `decide`'s own.
**Over:** waiting for the hourly `metadata_refresh`, which renews a show that airs once a day; a lookup per poll; a `fresh` flag passed through every source; the time of the last lookup in memory, which a restart loses.
**Because:** a new season can come out before the title lists it, and then the want holds no part a release could match. The file cache keeps a lookup for 24 hours, so a cached one returns the answer that lacked the season. A task-local reaches the one HTTP client without changing every source and its fake. The pacer is skipped because a feed shows a release once. The rate limit still holds, and the hour caps a show at 24 lookups a day.
**Revisit if:** a busy feed makes these lookups show in a source's rate limit.

## Answers that are kept

### Every search's answer is kept with its title, and may be acted on for 12 hours
**Chose:** one store, `last_search_result`, with one row per film, season or episode asked for. `Engine::gather` writes it for every search.

- Under 12 hours old, a row spares a search and can be downloaded from.
- Older, it only gives an estimate. Its download links are in a column of their own, set to null past 12 hours.
- A tracker that answered under 12 hours ago and was not asked now keeps its part of the row.

**Over:** a cache beside a history, which could disagree; deleting a row at 12 hours, which leaves an estimate nothing to read; reading each job's steps, which a title with no job lacks.
**Because:** links embed passkeys, and a release found last month may be gone.
**Revisit if:** the rows of a large library outgrow the rest of the store.

### An adopted file is told by its exact length, from the torrent's file list
**Chose:** a release listed within 0.1% of an adopted file, with nothing in its name against it, has its torrent file fetched once. Its file list is kept in `release_file_list`, by release id, and `title_read` serves it with `file_lists`. The file is that release when a video in the list has the same length, to the byte. A listed size equal to the file's also settles it (BEHAVIORS.md 2.21).

Any other release chosen over a file, adopted or placed, is judged again by its list at `fetch`, before the add (`Engine::judged_by_list`). Shadow reads the list before it records the choice. The file held goes back to `decide` with no refusal: the kept list rules it out from then on.
**Over:** the listed size within 0.1% alone, since a listing counts the .nfo and pictures, and two encodes may be that near; the list inside `last_search_result`, which each search writes anew, so the list would be fetched again; reading the list of every release that might hold a held file, one call for each on every search.
**Because:** only an exact length is proof. A torrent file fetched and never added to a client announces nothing. At `fetch` the torrent file is needed anyway, so the check costs no call in active, and one in shadow for each choice over a file.
**Revisit if:** a tracker counts a fetched torrent file as a download.

### The same name on another tracker may differ 4% in size
**Chose:** a placed file is a release of another tracker when both names have the same letters and digits and the sizes are within 4% (BEHAVIORS.md 2.21).
**Over:** 0.5% for every name, which took an upload packed with its sample for another release; reading both file lists, since archives name no video; 4% for names that only parse alike, since the parser drops the streaming service.
**Because:** of 125 same-named pairs on two trackers, 60 were within 0.5% and 63 more within 4%. For one pair the larger file list was read, and its sample accounts for the difference to within 10 KB. On one tracker, a second upload of a name may be a new encode, so 0.5% stays there.
**Revisit if:** two trackers list different encodes under one name.

## Searches for the tuner

### A tuning save offers a search of the library, and Apply takes its answers
**Chose:** a save without `search` queues nothing. With it, the preview's switch, each title it judges anew (BEHAVIORS.md 3.43) gets a `title.search` task and each running download the edit rules out is judged again (`Engine::search_tuned`). Whether a release can now beat a held file's score uses an upper bound on the gain (`tuning.rs`): every rise in a point, the largest rise of a used tracker, and a fall of the threshold, against the file's own change.

Once started, it runs one bulk `title.preview` task per title. That asks the trackers with no answer under 12 hours old, judges as a job would, and takes nothing. Apply starts jobs with those stored releases offered (`job::start_found`), so no tracker is asked twice. While it runs or waits for Apply, a save of a value it judges by is refused.
**Over:** searching at every save, asked or not; jobs that wait for a person's word; a shadow run; searching with values not saved.
**Because:** a person tunes several times before the numbers are right, and this asks the trackers once. Jobs hold their parts, so hundreds of waiting ones would stop every feed's upgrade meanwhile. An empty offer makes a job search, so none is started for a title nothing was found for.
**Revisit if:** what a feed brings during a long run often makes the page's rows wrong. Apply judges again, so only the row is out of date.

### A tuner card's search is stored, not a job
**Chose:** `release_rank` with `search` asks the trackers as `title_list_releases` does and stores the answers in `last_search_result`. It searches only when no search under 12 hours old holds every used tracker's answer. It answers at once with `searching`. The search runs in the background, one per title, and a `tuner_search` nudge tells the page when it ends. It is not a task, since it keeps nothing across a restart. A failure is kept in memory only, so after a restart the next ask searches.
**Over:** `title_search`, which starts a job that decides and grabs; `title_list_releases`'s half-hour memory cache.
**Because:** a card is for looking, so its search must change nothing. A memory cache would search every card again after each restart. A search inside the request died with a closed tab or a client timeout, and at one call a minute five shows take minutes.
**Revisit if:** a card should search a season other than its show's newest one out.

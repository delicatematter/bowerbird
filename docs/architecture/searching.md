# Searching

This doc exists so that Bowerbird finds what is wanted while it asks each Tracker as little as it can. Read it before you change when a search starts, what it asks, how a Feed is read, or how a search's answer is kept. Without it, the likely mistakes are a change that asks every Tracker for every Part, and one that loses a Release a Feed shows only once.

What happens to a Job after its search is in [engine.md](engine.md). The timers a person can change are in [schedules.md](schedules.md). A Tracker's own limits are in [trackers.md](trackers.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/searching-dark.svg">
  <img src="../diagrams/searching-light.svg" alt="Three things find Releases. A Feed is read every 15 minutes, and what it finds waits so something better can appear. An ask or a newly missing Part searches at once. An added Tracker, or a Feed gap, queues one search a minute for what is missing. Searches wait in line at each Tracker, one at a time, and choose at once. Decide then takes the best Release or none.">
</picture>

A Release reaches a Job in one of three ways:

1. **A Feed** brings each new Release once, at one request per poll. This is the main way.
2. **An ask, or a Part that just became missing,** is searched once, at once.
3. **An added Tracker, or a Feed gap,** starts one staggered search of what is missing, on that Tracker alone.

No timer searches for what is missing, and none looks for a better file but the `needs_upgrading` Schedule, for a Title whose Download had to finish first, or no longer fits its Profile ([downloads.md](downloads.md)). Otherwise a Feed brings one, or a search a person or an agent starts finds it.

Release dates start no search, except that a Part becomes missing on the day it is out.

## When a search starts

### Follow Feeds; search on add
**Chose:** a Part is searched once when it becomes missing, or when its Title takes a new Profile. After that a Feed brings it, or a search a person or an agent starts. No timer searches, and neither a failed search nor a failed Feed poll starts one.

A Tracker whose Feed is off is not monitored. Only an ask and a Part's first search reach it. Every other Job is `followed_only` and leaves it out.
**Over:** a search every 15 minutes over everything missing, each Part once a day; a daily search while a Feed fails; a wait that grows with a Part's age ([#168]); a separate timer for upgrades.
**Because:** a Feed sees every new Release at one request per poll. Searching on a timer costs a request per Part, day after day, and still misses what appears between searches. The two cases a Feed cannot cover, a new Tracker's old Releases and a gap of 2 hours or more, get [one search each](#what-is-missing-is-searched-once-staggered). A person who switches a Feed off wants the site left alone.
**Revisit if:** Parts stay missing for months while a Tracker holds a Release of them.

### Only a Want looks for better, by its Feeds or an ask
**Chose:** what may bring a better copy of a held file depends on its Title's Want:

| Want | Feed | An ask |
|---|---|---|
| open or done | yes | yes |
| canceled, or none | no | no |

An ask is a search by hand, a new Profile, Locked turned off ([#1790]), or a `want_add` that reopens the Want ([#1365]) or brings a canceled one back already done ([#2437]).

A Feed and an ask may replace the same files, by the same points (`replaceable`, then `decide`). Wanting better is not asked, and neither is where the search started.

A Locked Title gets no upgrade (BEHAVIORS.md 2.10). An upgrade running when Locked is set stops, unless it is a pick ([#1780]).
**Over:** a search that takes only files that want better, so one Release replaced a file from a Feed and not from a search; a timer that searches an open Want's files that want better and a done one's off target ([#2142]); upgrading every held file whose Title has a Profile, Want or not; never upgrading a done Want.
**Because:** a search costs Tracker requests, and a large Library's files want better for months. So nothing is searched for them unless somebody asks. A done film should still get the 4K that comes out years later, and a Feed is read anyway, so that costs no request. An ask is the sign that it is wanted now ([#1386]), and with the Feed off nothing else would bring it.
**Revisit if:** done Wants make the Feed's matching slow.

### What an Import or a scan finds missing starts no search
**Chose:** an Import and a scan start no search. A Part either finds missing carries `PartRecord::found_missing_at`, and pacing reads it as searched then (`SearchClock::searched`). So it waits for a Feed, or for the next staggered search. An ask or a new Scope searches it at once. An episode that comes out later is searched at once, as any is.
**Over:** the once-a-minute start of a Part never searched, which searched a whole imported Library within hours; a queued search per adopted Title ([#2792]); a flag on the Want alone, which its later episodes would wait for too.
**Because:** a first Import can bring in thousands of Titles, and no person asked for their downloads. Read as a search, the stamp needs no second clock.
**Revisit if:** people expect a small Import to search by itself.

### A change of many Titles asks before it searches
**Chose:** `task_add` and a Tuner's `settings_save` take `search`, off when left out. The Organizer and the Tuner send their Preview's switch, on when it opens. Off, a Task is stored `unsearched`: it makes its change and starts nothing, and a Replace leaves its Part to the Feeds. A plan counts the searches either way. A call by a Token with `search` is refused. A call on one Title (`title_set`, `title_save`, `want_search`) still searches by itself.
**Over:** always searching; a setting; hiding `task_add` from agents, which MCP has no way to do.
**Because:** one press can replace terabytes, so a person accepts that churn each time.
**Revisit if:** `tools/list` can leave an operation out.

### A new Profile searches at once; it is the Want's
**Chose:** a new Profile comes from `title_set`, `want_set` or a repeated `want_add`. It does two things at once:

- choosing Jobs are judged again and choose
- missing Parts and held files are searched, every season of a show

`title_set` refuses a Profile for a Title with no Want, and names `want_add`. Turning Locked off searches at once too, but only for held files ([#1790]): Locked never stopped the search for what is missing (BEHAVIORS.md 2.10).
A season turned on searches that season alone. A repeated `want_add` that brings Parts into a done Want searches those, not the files it holds.
**Over:** leaving held files to the Feeds; a Profile on a Title nobody asked for.
**Because:** changing the Profile is asking (BEHAVIORS.md 2.8). A Title has one Want for life ([#1057]), so its Profile is that Want's. One path judges and searches: a repeated `want_add` reaches `want_set` through `want::AskAgainOf`, which the Engine gives the store area at startup ([#860]).
**Revisit if:** a Title nobody asked for should still be upgraded.

### An ask searches what it brings into the Scope at once
**Chose:** a Part that an ask moves to `missing` is marked `PartRecord::asked`. The asks are `want_add` and `want_rescope`. The worker searches it at the start spacing, whatever its Jobs say. The next search Job to start for it clears the mark. Parts already in the Scope are left alone ([#1232]).
**Over:** comparing the ask's time with the last Job's; a list of asked Parts in memory.
**Because:** Jobs are stamped by the wall clock, so within one second a comparison either misses the ask or searches again and again. A list in memory is lost at a restart. The mark goes when a Job starts, not when it searches, so a Job that fails at once is still one try per ask. A Feed's Job does not clear it, since it judges only what the Feed offered.
**Revisit if:** something other than an ask should search a Part at once.

### Starts are spaced, not queued
**Chose:** the worker starts at most one match a minute. It also starts at most one search a minute for asked Parts and Parts never searched. The most overdue goes first. The Rate limit of each Tracker and Metadata source is the backstop.
**Over:** starting every due Part at once and letting the Rate limit queue them.
**Because:** hundreds of Wants would otherwise burst at every Tracker after a restart or an import, and queued requests hold Jobs in `searching`.
**Revisit if:** one spacing is wrong for both Trackers and the Metadata source.

## What is missing is searched once, staggered

### An added Tracker or a gap queues it
**Chose:** two things queue one search of everything missing, on their own Tracker alone (`Engine::missing_searches`):

- the first good poll of a Tracker's Feed, so the first Tracker at setup too
- a [Gap](trackers.md#a-feed-is-paged-back-to-a-cursor) that missed 2 hours or more (`GAP_SEARCHED_FROM`), at most once a day per Tracker (`FeedRow::missing_searched_at`)

The searches are `title.search_missing` Tasks, queued in the transaction that stores the poll. Each has a `not_before` a minute after the one before it, starting after any still queued ([tasks.md](tasks.md)). It asks only for what is missing when its turn comes; a pack it finds may still better held episodes. A Tracker added while such Tasks wait joins those of the same Parts. A Tracker whose Feed is off queues nothing.
**Over:** a timer over everything missing; starting them all at once; a list in memory; a guard against a suspiciously large number.
**Because:** a Feed shows only what is new, so a new Tracker's older Releases, and what a gap skipped, would never be seen. Those are the only two cases, so one pass covers them. In the queue, the searches survive a restart, show on every page and can be canceled. A site that posts more than 20 pages between every two polls would otherwise start a pass every 15 minutes: hence once a day. A Gap under 2 hours is accepted, by the project's ruling.
**Revisit if:** gaps are so common that a daily pass costs a Tracker real calls.

### A season missing more than one episode is one search
**Chose:** a season with more than one episode missing is asked for once ([#1641]), one with a single episode missing by that episode. A search a person asks for, and a new Profile, group the same way ([#1645]), held episodes too. What a season search leaves waits for a Feed or an ask. Specials and shows searched by air date are asked one episode at a time.
**Over:** one search per episode; searching each episode a season search left, alone, afterwards.
**Because:** a show missing 400 episodes in 20 seasons is 20 calls per Tracker, not 400. Most Adapters' season search also lists single episodes: Tracker One's asks for both, UNIT3D's and Torznab's filter by season, NexusPHP's reads `S02` anywhere in the name.
**Revisit if:** a Tracker's season search leaves its single episodes out. Tracker Three's and Tracker Two's are free text, and what they do with `S02` is not recorded.

## How a search asks

### Searches wait per Tracker, off the round
**Chose:** the round starts a Job's search in a task of its own (`Engine::search_apart`) and goes on. The task wakes the worker when it ends, and that round writes the outcome after [checking that nothing moved](engine.md#a-choice-judged-from-old-facts-is-dropped-at-the-write) ([#2940]).

- A Job asks all its Trackers at once, and each Tracker's queries in turn (`Asking::ask`).
- Each call waits in its Tracker's line (`TrackerLines`). One search runs at a Tracker at a time, and the turn goes round the Titles waiting.
- A Job that stops drops its search, which gives up its turn.
- Judging what a Feed offered asks no Tracker and stays in the round.
- Pick Release asks outside the lines, because a person is waiting.

**Over:** the round waiting for each search; every search straight to the Rate limit; Trackers asked in turn; one line for all Trackers.
**Because:** when the round waited, one slow Tracker held every other Job's searches, Download polls and Feed matches. The Rate limit refuses a call that would wait past 5 minutes, so ten searches queued at once at one a minute would fail the last five. Going round the Titles keeps one Title's ten seasons from holding up another Title's one search.

A search that a Tracker's limits hold back [waits as a Task](trackers.md#a-search-held-back-by-limits-waits-as-a-task-3179).
**Revisit if:** a Tracker allows calls so fast that one search at a time leaves its pace unused.

### An anime season is searched by name
**Chose:** a season Job of a show tagged `anime` asks by name alone, with no season. Decide and the Matcher match its Releases and files to Parts by Absolute number.
**Over:** asking for `S01`, as other shows do; searching each episode by its Absolute number.
**Because:** anime batches are named like `(01-12)`, so an `S01` search misses them. One search per episode costs a season's worth of quota and still misses the batch.
**Revisit if:** a long show's name search returns so many Releases that the season's fall past the pages read.

### One anime episode: Absolute number first, `SxxEyy` only if needed
**Chose:** a Job for one episode of a show tagged `anime` asks each Tracker by its Absolute number. It asks that Tracker again as `SxxEyy` only when no Release found holds the episode (`decide::held`) ([#1422]).
**Over:** always asking both ways; asking again only when the first search found nothing at all.
**Because:** a Tracker names an episode one way or the other, so always asking both doubles the quota spent. Finding something is not finding the episode: a substring search for `05` also matches `S01E05`, and full-text search drops words shorter than its minimum (MySQL's `ft_min_word_len` is 4).
**Revisit if:** a Tracker's first answer holds the episode only as a pack that loses to a single.

### An episode no Tracker names is asked as its season
**Chose:** a Job for one episode of a `Numbering::Seasons` show asks each Tracker for `SxxEyy`. A Tracker that answers with no Release is asked once more for `Sxx`, after any other order's numbers ([#2784]). What it finds is judged as any answer is (BEHAVIORS.md 4.4, 4.5).
**Over:** asking again while nothing found holds the episode, as for anime; never asking the season for one episode.
**Because:** some Trackers drop the single episodes once a pack is out. The Want then read Nothing found, though the pack was there.
**Revisit if:** a Tracker answers an episode search with unrelated Releases while it holds the episode only in a pack.

### A season asked lately is not asked again for one episode
**Chose:** the `Sxx` call is skipped at a Tracker that answered that season of the Title in the last day, by its stored Search steps (`job::season_asked`) ([#2787]).
**Over:** a record of its own of the seasons asked.
**Because:** the steps already name each Tracker that answered, so one that failed the season search still gets its call. A season asked by any Job counts, and nothing new is stored. A Job loses the Parts its Release left out (`job_part`), so the match goes by Title and season.
**Revisit if:** a season Job whose Release held one Part, which reads as an episode search, repeats `Sxx` calls often enough to show in the hourly cap.

## What a Feed brings

### Only a Feed's find waits; a search chooses at once
**Chose:** a Job whose Releases a Feed offered (`JobRow::fed`) waits before it chooses, so that something better can appear ([#1386]). It waits at Decide until `job.choose_at`: the first better Release's publish time plus `scoring.wait_for_better`. Meanwhile:

- it keeps every acceptable Release in `collected_release` and searches no more
- the Feed hands it what else appears for its Parts, and may move `choose_at` earlier, never later
- at `choose_at` it chooses from what it collected, and the rows go

Every other Job chooses at once. Two things end a wait early. A search by hand (`job::ask`) makes the Job search the Trackers and choose among that, the Feed's Releases and what it collected. A new Profile judges what was collected again and chooses. A staggered search skips Parts a running Job holds, so it never ends one. A season pack another Job takes [still takes a waiting episode](engine.md#a-full-season-wins-but-never-for-one-missing-episode).
**Over:** counting the wait from the publish time whatever found the Release; a stored flag for an ask.
**Because:** asking is the sign that it is wanted now, and only a Feed's find is not urgent. The wait is stored, so a restart keeps it. A second search would cost Tracker calls for what the Feed already brought.

At most 100 rows per Part are kept, the best by Decide's rank. A sweep each round drops rows no choosing Job holds. Pruning and the Want page read `full_season` from the name, and Decide ranks again at `choose_at`.
**Revisit if:** a Feed that misses Releases leaves a choosing Job with less than a search would find.

### A Feed match is a Job that judges what the Feed offered
**Chose:** a `follow` pass reads every Feed. Then it judges all their new Releases together, against every Title each one names (by `title::comparable`, over name and aliases). Where Decide accepts one, a Job starts with the accepted Releases stored on it (`job.offered`), and its Search step judges those instead of asking the Trackers. The column is cleared once a Release is chosen, so a Refusal searches for real.

Releases for different Parts of one Title start a Job each ([#1017]). The best Release's Parts get a Job with every accepted Release that holds any of them, and the rest go round again. So a Release with two episodes shares its Job with the singles of either.

A later pass may bring a Release for Parts a Job already holds. Where it goes depends on the Job:

| The Job | The Release joins |
|---|---|
| started by a Feed, not judged yet | `job.offered`; a worker that read `offered` before judges again ([#847]) |
| yet to search (`JobRow::unsearched`) | `job.from_feed`, judged with what the search finds ([#1489]) |
| choosing | what it collected |
| past choosing (Fetch, Process, Place) | its `alternatives` (next entry) |
| ended between the pass's read and its write | no Job; those Parts wait for the next Release or an ask |

**Over:** grabbing at the poll, outside a Job; a search per match; judging each Feed as it is read.
**Because:** one path, Decide in a Job, picks and explains every grab. Judging at the poll keeps a Feed full of rejects from starting a Job each. Judged one Feed at a time, the second Feed's Releases reached no Job, because the first Feed's Job was not choosing yet ([#726]). The cost of judging together: one failed judgment leaves every Feed of the pass for the next.

A Feed shows a Release once, so dropping one can lose it for good. That is why an ask moves a waiting Job's `offered` into `from_feed` ([#1669]): a Tracker's search often does not list a new Release yet, and left in `offered` it would turn the search into judging that one Release.
**Revisit if:** offered Releases go stale before the Job reaches Fetch, like while it waits on the Rate limit.

### A placed Job's alternatives are judged as a Feed's Releases
**Chose:** a Job that places keeps its `alternatives` on the ended record. The next round judges them against what is now held, as a Feed's new Releases, then clears them. One still better starts a Feed's Job, which waits `wait_for_better` from its publish time. Every round looks for them, so a restart in between loses nothing ([#1448], [#1469]).

The list holds the best 20 (`job::ALTERNATIVES_KEPT`). A Feed's Release that arrives during the Download is ranked with the kept ones, and the worst goes. A Job that takes a Part from another gets that Job's Feed Releases unjudged (`job::apply`), even past 20, until the next offer ranks the list ([#1668], [#1724]).
**Over:** judging them in memory right after the placing; letting the Feed see them again; turning a Release away when the list is full; judging a taken Job's Releases inside `job::apply`.
**Because:** a Feed marks a Release seen once a Job takes it, and a better copy often comes minutes after the first. A popular episode's search fills the list, so turning newcomers away lost the better copy for good. They are not kept as Feed rejects, since Decide accepted them and some came from a search. `apply` runs in a store transaction with no Profile or Tracker points to rank by.
**Revisit if:** ranking the list shows in a Feed poll's time.

### A Feed Release for an unlisted episode looks its show up again
**Chose:** a Feed may name a season or episode its show's Title does not list, but its Scope would take. Before the pass judges, that show is refreshed at once, past the File cache, unless this process refreshed it in the last hour ([#1770]). The lookup runs inside `past_the_cache`, a task-local that the Metadata sources' client reads. It takes no turn from the match pacer. What the source still lacks is kept as a `not_listed` Feed reject, ahead of Decide's own.
**Over:** waiting for the daily `title_refresh`; a lookup per poll; a `fresh` flag passed through every source; a stored lookup time.
**Because:** a new season can come out before the Title lists it, and then the Want holds no Part a Release could match. The File cache keeps a lookup for 24 hours, so a cached one returns the answer that lacked the season. A task-local reaches the one HTTP client without changing every source and its fake. The pacer is skipped because a Feed shows a Release once. The Rate limit still holds, and the hour caps a show at 24 lookups a day.
**Revisit if:** a busy Feed makes these lookups show in a source's Rate limit.

## Answers that are kept

### Every search's answer is kept with its Title, and may be acted on for 12 hours
**Chose:** one store, `last_search_result`, with one row per film, season or episode asked for. `Engine::gather` writes it for every search.

- Under 12 hours old, a row spares a search and can be downloaded from.
- Older, it only gives an estimate. Its download links are in a column of their own, set to null past 12 hours.
- A Tracker that answered under 12 hours ago and was not asked now keeps its part of the row.

**Over:** a cache beside a history, which could disagree; deleting a row at 12 hours, which leaves an estimate nothing to read; reading each Job's steps, which a Title with no Job lacks.
**Because:** links embed passkeys, and a Release found last month may be gone.
**Revisit if:** the rows of a large Library outgrow the rest of the store.

### An adopted file is told by its exact length, from the torrent's file list
**Chose:** a Release listed within 0.1% of an adopted file, with nothing in its name against it, has its torrent file fetched once. Its File list is kept in `release_file_list`, by Release id, and `title_get` serves it with `file_lists`. The file is that Release when a video in the list has the same length, to the byte. A listed size equal to the file's also settles it (BEHAVIORS.md 2.21).
**Over:** the listed size within 0.1% alone, since a listing counts the .nfo and pictures, and two encodes may be that near; the list inside `last_search_result`, which each search writes anew, so the list would be fetched again.
**Because:** only an exact length is proof. A torrent file fetched and never added to a client announces nothing.
**Revisit if:** a Tracker counts a fetched torrent file as a download.

## Searches for the Tuner

### A tuning save offers a search of the Library, and Apply takes its answers
**Chose:** a save without `search` queues nothing. With it, the Preview's switch, each Title below gets a `title.search` Task and each running Download the edit rules out is judged again (`Engine::search_tuned`). `settings_save`'s joint check (`tuning_save`) works out which Titles the save judges anew, and, without `search`, offers a search of them (`library_search`):

- each Title under a Profile whose Levels changed
- each Title with a held file that newly wants better
- each Title with a held file whose score a Release can now beat (`tuning.rs`)

The last one uses an upper bound on the gain: every rise in a point, the largest rise of a used Tracker, and a fall of the threshold, against the file's own change.

Once started, it runs one bulk `title.preview` Task per Title. That asks the Trackers with no answer under 12 hours old, judges as a Job would, and takes nothing. Apply starts Jobs with those stored Releases offered (`job::start_found`), so no Tracker is asked twice. While it runs or waits for Apply, a save of a value it judges by is refused.
**Over:** searching at every save, asked or not; Jobs that wait for a person's word; a Shadow run; searching with values not saved.
**Because:** a person tunes several times before the numbers are right, and this asks the Trackers once. Jobs hold their Parts, so hundreds of waiting ones would stop every Feed's upgrade meanwhile. An empty offer makes a Job search, so none is started for a Title nothing was found for.
**Revisit if:** what a Feed brings during a long run often makes the page's rows wrong. Apply judges again, so only the row is out of date.

### A Tuner card's search is stored, not a Job
**Chose:** `release_rank` with `search` asks the Trackers as `release_list` does and stores the answers in `last_search_result` ([#2839]). It searches only when no search under 12 hours old holds every used Tracker's answer. It answers at once with `searching`. The search runs in the background, one per Title, and a `tuner_search` Nudge tells the page when it ends ([#2845]). It is not a Task, since it keeps nothing across a restart. A failure is kept in memory only, so after a restart the next ask searches.
**Over:** `want_search`, which starts a Job that decides and grabs; `release_list`'s half-hour Memory cache.
**Because:** a card is for looking, so its search must change nothing. A Memory cache would search every card again after each restart. A search inside the request died with a closed tab or a client timeout, and at one call a minute five shows take minutes.
**Revisit if:** a card should search a season other than its show's newest one out.

[#168]: https://github.com/delicatematter/bowerbird/issues/168
[#726]: https://github.com/delicatematter/bowerbird/issues/726
[#847]: https://github.com/delicatematter/bowerbird/issues/847
[#860]: https://github.com/delicatematter/bowerbird/issues/860
[#1017]: https://github.com/delicatematter/bowerbird/issues/1017
[#1057]: https://github.com/delicatematter/bowerbird/issues/1057
[#1232]: https://github.com/delicatematter/bowerbird/issues/1232
[#1365]: https://github.com/delicatematter/bowerbird/issues/1365
[#1386]: https://github.com/delicatematter/bowerbird/issues/1386
[#1422]: https://github.com/delicatematter/bowerbird/issues/1422
[#1448]: https://github.com/delicatematter/bowerbird/issues/1448
[#1469]: https://github.com/delicatematter/bowerbird/issues/1469
[#1489]: https://github.com/delicatematter/bowerbird/issues/1489
[#1641]: https://github.com/delicatematter/bowerbird/issues/1641
[#1645]: https://github.com/delicatematter/bowerbird/issues/1645
[#1668]: https://github.com/delicatematter/bowerbird/issues/1668
[#1669]: https://github.com/delicatematter/bowerbird/issues/1669
[#1724]: https://github.com/delicatematter/bowerbird/issues/1724
[#1770]: https://github.com/delicatematter/bowerbird/issues/1770
[#1780]: https://github.com/delicatematter/bowerbird/issues/1780
[#1784]: https://github.com/delicatematter/bowerbird/issues/1784
[#1790]: https://github.com/delicatematter/bowerbird/issues/1790
[#2142]: https://github.com/delicatematter/bowerbird/issues/2142
[#2437]: https://github.com/delicatematter/bowerbird/issues/2437
[#2784]: https://github.com/delicatematter/bowerbird/issues/2784
[#2787]: https://github.com/delicatematter/bowerbird/issues/2787
[#2839]: https://github.com/delicatematter/bowerbird/issues/2839
[#2845]: https://github.com/delicatematter/bowerbird/issues/2845
[#2940]: https://github.com/delicatematter/bowerbird/issues/2940

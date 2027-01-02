# Compare

In shadow, Bowerbird runs beside Sonarr and Radarr and downloads nothing. Compare puts its choices next to theirs, so a person can judge Bowerbird before it goes active. Read this before you change the crate `bowerbird-compare`: most of it is about not blaming the wrong side, and a small change can make a row say something false.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/compare-dark.svg">
  <img src="../diagrams/compare-light.svg" alt="Every 15 minutes, in shadow only, Compare reads the history of Sonarr and Radarr, imports what was added there, and searches once for a grab Bowerbird has no choice for. A row joins their grab and Bowerbird's shadow choice by ids. Where the two scores are closer than the upgrade threshold, the row reads Matched, else Differed. A side that chose nothing has the held file's score. When only they grabbed, the first cause that holds says why Bowerbird chose nothing. When only Bowerbird chose, their file's cutoff says why they did not.">
</picture>

The poller fills the store: their history, and one search for some of their grabs. `compare_list` works out every row from the store at each call, and keeps no outcome. The engine never calls this crate. The import that the poller runs is in [import.md](import.md).

## Reading their history

### The poller is the crate's own loop, not a schedule
**Chose:** `Poller` runs only in shadow, started from `main.rs`. It reads history every 15 minutes, imports what was added since, and runs the whole import every hour.
**Over:** one more schedule.
**Because:** schedules are a fixed list shown in both modes. One that only shadow runs would need a mode check in schedules (invariant 7). The cost: no "run now".
**Revisit if:** people want to read their history on demand.

### History is read by time, not by page
**Chose:** each poll asks `/api/v3/history/since` from a minute before the newest record kept. Each record is kept once by source and id, and `compare_read` moves in the same transaction.
**Over:** the paged `/api/v3/history`, resumed by page number.
**Because:** a restart or a new build must neither read a record twice nor skip one. Pages are offsets: deleting a series deletes its history and shifts every later page. A time is a key. The minute's overlap covers a record written late in the same second.
**Revisit if:** a poller is down long enough that one answer gets large. It is read whole, up to 256 MiB.

### The first read goes back 30 days
**Chose:** a source with no `compare_last_read` row, one that never answered, starts its read 30 days back. A record kept without its size gains it when read again.
**Over:** reading back at every start; a table marking the read back done; a setting; waiting for both sides to act on the same film or episode.
**Because:** a source's grabs before it is compared are no rows, but Compare must know of them. Without them, a choice of Bowerbird's for a film they had just grabbed would say that they chose nothing. A read back at every start would fetch weeks of records, each with its show and episode attached. The last read already says that a source answered, in the transaction that keeps its records. To read a store back again, delete its `compare_last_read` rows.
**Revisit if:** 30 days of a large library nears the 256 MiB answer limit.

### A source is compared from one stored moment
**Chose:** `compare_from` holds one time per source, set once by the first poll that finds all of these:
- an import has read the source whole (`compare_cutoff_read`)
- a feed was read
- no `media_path.scan` task waits or runs (`Engine::follows_releases`).

A grab before it is no row and is not searched for. A film or episode whose only grabs are from before has no row either, whatever Bowerbird chose. A source with no time yet has no row at all.

A grab of a part whose first search still waits is no row until that search has run. `first_searches` reads it from the part's `title.search_missing` task and `last_search_result`, so nothing more is stored.
**Over:** when its history was first read; a mark on each record or title; working the time out from the event log at each call.
**Because:** the history is read before the first import has run, so weeks of grabs read Not wanted or Not seen, though Bowerbird was not there or did not know the title. The costs:
- With no tracker whose feed is read, Compare stays empty.
- While first searches run, one a minute, a part they grabbed has no row, even one Bowerbird already chose from a feed.

**Revisit if:** the scans of a first import keep Compare empty for days.

### The last read is stored
**Chose:** each poll that answers writes its time to `compare_last_read`, in the transaction that moves `compare_read`. `compare_list` serves both, and `late` once the last read is over two polls old.
**Over:** keeping the time in the poller's memory.
**Because:** the read point stays put on a quiet night, so it cannot tell a quiet night from a stopped reader. A time in memory is lost at a restart, and a source down since then would have no last read to show.

### What is kept of a history record
**Chose:** four events are kept:

| Their event | Kept as |
|---|---|
| `grabbed` | `grabbed` |
| `downloadFolderImported` | `imported` |
| `downloadFailed` | `failed` |
| a file deleted for `Upgrade` | `deleted` |

Each keeps the ids that join it, the release name, quality, size, indexer name, `guid`, info URL and download id. A grab also keeps its `releaseSource` and custom format score. A link is kept only as its hash, taken without its secret parameters and user-info. Their `downloadUrl` is not kept, because nothing reads it. Renames, ignored downloads, folder imports and other deletes are left out.
**Because:** where only they grabbed, Compare must say whether Bowerbird saw their release. That match uses the site's own id where they give one, else the name. What found the grab, and its score, is all their history says about why. A Prowlarr or tracker link carries a key or passkey, which the store must not hold. A hash is enough, because the one use of a link is whether it equals our info URL ([below](#refused-and-ruled-out-come-from-what-is-stored)). A row stored before this holds its link, hashed as it is read.

### A failed read is a warning
**Chose:** a read that fails raises `history_unreadable` for that source, its cause in the message. An answer whose records all fail to decode counts as failed. The next read that works closes it.
**Over:** a log line only.
**Because:** otherwise only the log says why Compare is empty.

### Only the start poll tries a read again
**Chose:** in the poll at start, a read with no answer or an error answer is tried again after 5, 10, 20 and 40 seconds. Only then is it a warning. Later polls try once.
**Over:** trying again in every poll.
**Because:** when a machine starts, the network or Sonarr itself comes up a moment after Bowerbird. Without the tries, each start raised warnings that stayed open until the next poll. Later, a source that does not answer is news, and the next poll is the next try. A refused key or an unreadable answer is an answer, so it is not tried again.
**Revisit if:** a short outage mid-run raises warnings people learn to ignore.

### Their cutoff comes from the hourly import's read
**Chose:** each whole import, the hourly one or a person's, keeps every file's `qualityCutoffNotMet` in `compare_cutoff`. It says why they chose nothing. A whole read replaces a source's set; one stopped short only adds and updates.
**Over:** a read of Compare's own; the file they held at Bowerbird's choice.
**Because:** the import already reads every film and episode file each hour. A second read would double the calls to Sonarr, two per show. Their history keeps no cutoff, so the word at the time of the choice is not there to read. The costs:
- The word is up to an hour old, and is about the file they hold now.
- `qualityCutoffNotMet` covers quality only, so Cutoff met can still mean they would upgrade for a custom format score.

It already follows the profile's upgrade switch. With upgrades off, `qualityCutoffNotMet` is judged against the profile's first allowed quality, not its cutoff.

## Searching for their grab

### Compare searches for a grab Bowerbird has no choice for
**Chose:** one search per grab: a film, an episode, or a pack's episodes of one season. It goes through `Engine::list_releases_held_at`, the release list's own operation, judged against the file held at their grab. BEHAVIORS.md 5.25 says which grabs. The answer is kept per record in `compare_search`, so no grab is searched twice. With the release it would take it keeps that release's facts and why it won, and the facts of theirs.
**Over:** leaving it to the engine; a ranking of Compare's own; searching every grab Bowerbird chose nothing for.
**Because:** a film added there is grabbed within a minute, and its file is often there before the next poll. The engine then never searches it, and Bowerbird's side has nothing to compare. A part still missing is the engine's own to search: a Compare search there would ask the trackers twice. A title not matched yet has no episode parts, so its grab waits for a later poll.
**Revisit if:** the engine is often slower than their download, so a missing film's row has neither side's choice.

### A search that takes nothing is why Bowerbird chose nothing
**Chose:** the search's answer becomes the cause (BEHAVIORS.md 5.25). When it lacks their release and was refused or a tracker failed, the row keeps its other cause and `seen` is null.
**Over:** matching their indexer's name to one of Bowerbird's trackers.
**Because:** whether the search listed their name is what Bowerbird can measure. It keeps a release only they could see from reading as a fault of the choice. A tracker that did not answer may carry it, so only a full answer says Not seen. The tracker that failed is named beside the reason, matched by name to their indexer where one fits. The name only picks what to show, never the cause.

## Joining the two sides

### A row is joined by ids both sides hold
**Chose:** a film joins by TMDB id; an episode by its show's TVDB id with season and episode number. A show's episodes for which both sides chose the same releases, for one cause, fold into one row, following each other or not. Release names compare as `comparable` writes them, everywhere here. An import takes the name of the grab it came from, by download id. Their reason for no choice is what most episodes have. A fold whose episodes were filled and bettered has no kind.
**Over:** joining by name; one row per episode.
**Because:** names differ between their metadata and ours, and these ids are in both stores. Folding makes a season pack one row instead of ten. A pack still fits only some episodes of its season, so a fold of neighbors alone made one pack several rows. Imports are named by their files, one per episode, and each source writes a release's dots and spaces its own way.
**Revisit if:** a show Bowerbird follows by another id than TVDB.

### A shadow choice before the window still counts
**Chose:** `compare_list` reads both sides from a day before `since`, and every older shadow choice whose job still holds it. A row needs a shadow choice or a grab inside the window.
**Over:** reading only the window.
**Because:** a shadow choice at 23:50 and a grab at 00:10 would read as theirs alone in a window that starts at midnight. A choice a job holds is Bowerbird's answer until the job ends, so their grab weeks later is measured against it.

## What a row says

### The outcome is the two scores
**Chose:** a row is Matched when the two scores are closer than the kind's upgrade threshold (BEHAVIORS.md 5.12). A side that chose nothing stands as the file held. A level, or Bowerbird ruling their release out, changes nothing: Why says it.
**Over:** comparing release names; marking the quality, HDR, tracker or size that differs; the whole upgrade rule asked both ways, by which a level can set two close scores apart.
**Because:** two groups' releases of one score are the same find, and equal names with another word in them marked rows nobody needs to look at. One number against one setting is a rule a person can check on the row. No outcome is stored: each call works it out, so changing the rule needs no mapping.

### Scores come from the judging that chose, else from one now
**Chose:** a side's facts are those its job's `rule chain` step or Compare search kept. A release with none is judged now through `bowerbird_profiles::judge`, on its name and size, and then the row's tracker points are left out on both sides. Its size is spread over the parts `decide` would measure it over, by `bowerbird_engine::ReleaseMeasure`, not only the row's. A grab with no size has that of the files the row imported, over the row's own parts. `full_season` points are left out on every side.
**Over:** judging every release again at each call; leaving a row without scores.
**Because:** a second judging can disagree with the one that chose. But their releases are often in no job, and a row with one score answers nothing. A release judged by name has no tracker, and a held file has no full season, so points for either would set the sides apart by nothing in the file.
**Revisit if:** the sides differ by tracker points often enough that people miss them.

### Counts are of films and shows
**Chose:** a film or show with any differed row counts once, as Differed. The Matched filter leaves out every row of such a one.
**Over:** counting rows; counting a show under both words.
**Because:** a show with ten differed episodes is one thing to look at, and the two counts add up to the films and shows on the page.

### A name differs only by season and episode
**Chose:** `named_differs` is true when a name's season and episode cover none of the row's episodes. A pack covers its season. A name with only an absolute number or an air date never differs.
**Over:** also comparing absolute numbers against the parts'.
**Because:** a row is keyed by season and episode, and the scene numbering gap is about seasons. Absolute numbers would need each part's from the store, and anime already follows the source's. `named` still shows them, so an agent can count them by eye.
**Revisit if:** anime grabs turn out filed under another episode than their number.

### A choice's kind comes from `decide`'s own comparison
**Chose:** the kind, the chosen level and `decide`'s reason come from the job's latest accepted `rule chain` step for that release. The kind reads the levels of the comparison that covers the part (`Comparison::covers`):

| The part | Kind |
|---|---|
| no comparison covers it, and no file was held at the choice (`media_file::on_disk_at`) | Missing |
| no comparison covers it, and a file was held | none |
| the held file is incomplete | Missing |
| the chosen level is above the held one, or the held file is below every level | Higher level |
| the chosen level is the held one or below | Same level |

**Over:** judging the held file again under today's profile; the job's `shadowed_over`.
**Because:** a second judging disagreed with the comparison beside it: one pack's rows read two kinds. A profile or file change judges a waiting choice again and writes a new step, so the step is already today's reading. `shadowed_over` holds the files of the job's latest choice only.
**Revisit if:** a step's comparison stops covering every held part it takes.

## Why Bowerbird chose nothing

The first cause that holds is given. A kept search that would take nothing then replaces it ([above](#a-search-that-takes-nothing-is-why-bowerbird-chose-nothing)), but a row already Not seen keeps its verdict.

| Order | Cause | When |
|---|---|---|
| 1 | Not wanted | no title has the ids, the want is canceled, or its scope leaves the part out |
| 2 | Looking up | the want waits for a metadata match |
| 3 | Not listed | no part has the episode yet |
| 4 | Not wanted | the want looked for nothing better than the file held at their grab |
| 5 | Refused | one of the part's refusals names their release |
| 6 | Ruled out, Choosing or Not better | a job judged their release |
| 7 | Ruled out or Not better | a feed rejected their release |
| 8 | Not listed | the part was made after their grab |
| 9 | Choosing | a job of the part still searches or chooses, or Compare's own search for the grab is due |
| 10 | Not seen | none of the above; it carries a verdict |

### Not wanted is read from the want now
**Chose:** Not wanted is read from the want's scope as it is now, before every other cause. A part narrowed out of the scope reads Not wanted because `apply_scope` skips it.
**Over:** reading what the want was at their grab.
**Because:** the store keeps a want's scope, not its history. Reading it at the grab would mean replaying `title.request_canceled` and the scope changes from the event log. The cost: a want canceled after their grab reads Not wanted, though Bowerbird was looking then.
**Revisit if:** people cancel a want often after the other side grabbed it.

### A held file is judged as it was at their grab
**Chose:** a part that held a file at their grab reads Not wanted when the want looked for nothing better than it. The rule is wanting better (BEHAVIORS.md 2.9), from `bowerbird_engine::looks_for_better`, not the score that decides a replacement. The file is the one recorded by then that no scan had found gone and no upgrade had replaced. The want's state and a pick are read now. This check comes before Refused, so a refused release over a good-enough file reads Not wanted.
**Over:** a cause of its own (`good_enough`); judging the file held now.
**Because:** a common row is a film they grabbed while it was missing. The scan adopts their file after, so the file held now would read Not wanted, though Bowerbird was looking. The costs:
- A file recorded again at its own path keeps only its newest record. Before that it reads as no file, and the grab reads Not seen.
- A file that went missing before their grab and came back after loses its `gone_at`, so it reads as held at the grab.

**Revisit if:** Radarr or Sonarr often upgrade a file in place under the same name.

### A title that came with their file was never turned away
**Chose:** Not wanted is skipped when the title was made after their grab and its file has the size that grab imported. The causes after it apply.
**Over:** a cause of its own.
**Because:** a film they do not monitor comes in locked with its file. Bowerbird did not know it at the grab, so it had not decided anything.

### Refused and Ruled out come from what is stored
**Chose:** `compare_list` looks up their grabbed release by name in the part's refusals and in its jobs' `rule chain` steps. Then it looks in the title's feed rejects: first by their `guid` or info URL against ours, then by name. A feed's match gives one of these reasons:
- Its tracker is not used for the title (`passed_over`), the source did not list the episode (`not_listed`), or its media path was not loaded (`not_loaded`): judged when the feed showed it.
- Any other: `release_explain`'s answer now, but only when that answer turns the release down.

**Over:** also looking it up in `release_seen`; asking `release_explain` for a job's release too; matching a feed reject by their indexer's name.
**Because:**
- A job's stored step says why the release lost when it was judged.
- A feed reject keeps no verdict except those two ([wants.md](wants.md)), so only `release_explain` can answer. Those two are facts of the poll. By now the tracker may be used for the title, or the source may list the episode.
- `release_explain` reads the stored title by its id, as a search does, but cannot see the tracker. A reject it would take has no reason, since a winner's words must not read as a loss.
- The `release_seen` ids hash our tracker id and the site's torrent id, and their history gives neither.
- Their indexer's name is theirs, not our tracker id. A site link names the tracker already.

**Revisit if:** their links rarely equal ours, so a name match picks another tracker's copy.

### Not listed is read from when the part was made
**Chose:** a row nothing else explains reads Not listed when its title's id was made before their grab and its part's id after. Ids sort by when they were made (`made_at`).
**Over:** a stored listing time; reading every part as listed always.
**Because:** the store keeps no listing time, and a new field would be empty on every part already stored. A title made after their grab, as after the first read mostly, is judged instead: Bowerbird did not know it then. The cost: a part made again under a new id reads the newer time.

### A Not seen row carries a verdict on their release
**Chose:** `compare_list` judges each Not seen row's release through `bowerbird_profiles::judge`, the path `release_explain` uses. It gives the stored title with its aliases and tags, the other titles of the same name, their grab's size, the parts it is measured over and the file held at their grab. It judges every such row, off the store.
**Over:** a judge of Compare's own; judging only the rows served; asking a tracker.
**Because:** one path keeps one set of rules. The held file is measured by `bowerbird_engine::held_measured`, `decide`'s measure: a multi-episode file's bytes split across its parts, over its own running time when its container gives one.
**Revisit if:** a verdict and `decide` disagree.

## Shadow choices and Switch to active

### A waiting choice is judged again when what it was judged from changes
**Chose:** each round compares a waiting shadow choice's profile and its parts' live files with what this process last judged it from, kept in memory.
**Over:** a stored fingerprint, which is a store change; hooks on every write of a profile or a media file, where one missed writer leaves a stale choice; judging every choice every round.
**Because:** it reads the facts `decide` reads, so no writer is missed, for one short read per choice per round. Judging runs off the store lock, and each choice writes in its own short transaction. On a release build with 100 waiting choices, a round takes 0.07 s, 0.11 s when a start judges all of them again, and 0.32 s when a saved profile ends all of them.
**Revisit if:** that read shows in a round's time.

### Switch to active judges the files held, not the choices waiting
**Chose:** `shadow_plan` asks `CompiledProfile::upgrade` whether a release at the first level's quality and target size would replace each held file. `shadow_leave` then queues, locks or skips those titles, and drops the waiting choices over held files. The mode stays `settings_save`'s.
**Over:** a list of the waiting choices, which holds only what trackers happened to offer so far; a rule of its own for "meets its profile".
**Because:** the list is whole on the first day and needs no tracker, and it cannot disagree with what active later replaces. Language and tracker points are the same on both sides, so they never list a file.
**Revisit if:** a title is listed that nothing on its trackers can improve, often enough to matter.

### Skip and Lock leave jobs that only fill
**Chose:** `shadow_leave` marks each waiting choice it keeps `JobRecord::fills_only`, and the job's `decide` in active judges the title as if Locked. So a pack brings only what is missing. The mark goes with a search a tracker's limit holds back (`OwedSearch::fills_only`) and with a job started for the rest of the parts. Queue clears it.
**Over:** taking only the held episodes from the choice, where the new search finds the same pack and replaces the rest of the season; canceling every choice that would replace a file, which leaves a season's missing episodes with no search; a lock on the title for a time.
**Because:** active decides each choice afresh, so what the person answered has to reach that search. A feed's release starts a job with no mark, so later upgrades come as usual.
**Revisit if:** a second kind of search should replace nothing.

### The first start in active scans before a job decides
**Chose:** with shadow choices waiting, the first round in active queues a scan of every media path. Until the scans end, no job at `search` or `decide` goes on, and no shadow choice is decided again. A scan that is refused ends the wait too.
**Over:** a scan inside `shadow_leave`, which takes minutes on a large library and misses what comes in before the restart; a scan at every start.
**Because:** the shadow import is hourly and the library scan runs every 6 hours, so a file Radarr or Sonarr just placed is not known here. Active imports nothing from them.
**Revisit if:** downloads wait too long after a switch on a very large library.

### Queue spaces its searches with `not_before`
**Chose:** one `title.search` task per listed title, `SEARCH_SPACING` apart.
**Over:** a schedule, or a pace of its own.
**Because:** [a task can already wait for a time](tasks.md#a-task-can-wait-for-a-time), and the list of tasks already shows and cancels it.
**Revisit if:** a run that stays open for weeks hides other tasks.

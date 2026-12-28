# Compare

In Shadow, Bowerbird runs beside Sonarr and Radarr and downloads nothing. Compare puts its choices next to theirs, so a person can judge Bowerbird before it goes Active. Read this before you change the crate `bowerbird-compare`: most of it is about not blaming the wrong side, and a small change can make a row say something false.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/compare-dark.svg">
  <img src="../diagrams/compare-light.svg" alt="Every 15 minutes, in Shadow only, Compare reads the history of Sonarr and Radarr, imports what was added there, and searches once for a grab Bowerbird has no choice for. A row joins their grab and Bowerbird's Shadow choice by ids. The same Release name reads Matched. Two names read Differed, with what differs. When only they grabbed, the first cause that holds says why Bowerbird chose nothing. When only Bowerbird chose, their file's cutoff says why they did not.">
</picture>

The poller fills the store: their history, and one search for some of their grabs. `compare_list` works out every row from the store at each call, and keeps no outcome. The engine never calls this crate. The Import that the poller runs is in [import.md](import.md).

## Reading their history

### The poller is the crate's own loop, not a Schedule
**Chose:** `Poller` runs only in Shadow, started from `main.rs`. It reads history every 15 minutes, imports what was added since, and runs the whole Import every hour.
**Over:** a sixth Schedule.
**Because:** Schedules are a fixed list shown in both modes. One that only Shadow runs would need a mode check in Schedules (invariant 7). The cost: no "run now".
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
- an Import has read the source whole (`compare_cutoff_read`)
- a Feed was read
- no `media_path.scan` Task waits or runs (`Engine::follows_releases`).

A grab before it is no row and is not searched for. A film or episode whose only grabs are from before has no row either, whatever Bowerbird chose. A source with no time yet has no row at all.

A grab of a Part whose first search still waits is no row until that search has run. `first_searches` reads it from the Part's `title.search_missing` Task and `last_search_result`, so nothing more is stored.
**Over:** when its history was first read; a mark on each record or Title; working the time out from the Event log at each call.
**Because:** the history is read before the first Import has run, so weeks of grabs read Not wanted or Not seen, though Bowerbird was not there or did not know the Title. `compare_list` checks the time as it reads, so the records an older build kept need no change. The costs:
- A store from before this begins at the first such poll after the update, so its older rows go.
- With no Tracker whose Feed is read, Compare stays empty.
- While first searches run, one a minute, a Part they grabbed has no row, even one Bowerbird already chose from a Feed.

**Revisit if:** the scans of a first Import keep Compare empty for days.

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

Each keeps the ids that join it, the release name, Quality, size, indexer name, `guid`, info URL and download id. A grab also keeps its `releaseSource` and custom format score. A link is kept only as its hash, taken without its secret parameters and user-info. Their `downloadUrl` is not kept, because nothing reads it. Renames, ignored downloads, folder imports and other deletes are left out.
**Because:** where only they grabbed, Compare must say whether Bowerbird saw their Release. That match uses the site's own id where they give one, else the name. What found the grab, and its score, is all their history says about why. A Prowlarr or tracker link carries a key or passkey, which the store must not hold. A hash is enough, because the one use of a link is whether it equals our info URL ([below](#refused-and-ruled-out-come-from-what-is-stored)). A row stored before this holds its link, hashed as it is read.

### A failed read is a Warning
**Chose:** a read that fails raises `history_unreadable` for that source, its cause in the message. An answer whose records all fail to decode counts as failed. The next read that works closes it.
**Over:** a log line only.
**Because:** otherwise only the log says why Compare is empty.

### Only the start poll tries a read again
**Chose:** in the poll at start, a read with no answer or an error answer is tried again after 5, 10, 20 and 40 seconds. Only then is it a Warning. Later polls try once.
**Over:** trying again in every poll.
**Because:** when a machine starts, the network or Sonarr itself comes up a moment after Bowerbird. Without the tries, each start raised Warnings that stayed open until the next poll. Later, a source that does not answer is news, and the next poll is the next try. A refused key or an unreadable answer is an answer, so it is not tried again.
**Revisit if:** a short outage mid-run raises Warnings people learn to ignore.

### Their cutoff comes from the hourly Import's read
**Chose:** each whole Import, the hourly one or a person's, keeps every file's `qualityCutoffNotMet` in `compare_cutoff`. It says why they chose nothing. A whole read replaces a source's set; one stopped short only adds and updates.
**Over:** a read of Compare's own; the file they held at Bowerbird's choice.
**Because:** the Import already reads every film and episode file each hour. A second read would double the calls to Sonarr, two per show. Their history keeps no cutoff, so the word at the time of the choice is not there to read. The costs:
- The word is up to an hour old, and is about the file they hold now.
- `qualityCutoffNotMet` covers quality only, so Cutoff met can still mean they would upgrade for a custom format score.

It already follows the profile's upgrade switch. With upgrades off, `qualityCutoffNotMet` is judged against the profile's first allowed quality, not its cutoff.

## Searching for their grab

### Compare searches for a grab Bowerbird has no choice for
**Chose:** one search per grab: a film, an episode, or a pack's episodes of one season. It goes through `Engine::list_releases_held_at`, the Release list's own operation, judged against the file held at their grab. A grab is searched for only when all of these hold:
- Bowerbird holds a file for it now.
- Its Want looks for better than the file held at their grab, or no file was held then.
- Bowerbird made no Shadow choice for it from a day before the grab on.
- The grab came after [the source is compared](#a-source-is-compared-from-one-stored-moment), and within the last day.

The answer is kept per record in `compare_search`, so no grab is searched twice.
**Over:** leaving it to the engine; a ranking of Compare's own; searching every grab Bowerbird chose nothing for.
**Because:** a film added there is grabbed within a minute, and its file is often there before the next poll. The engine then never searches it, and Bowerbird's side has nothing to compare. A Part still missing is the engine's own to search: a Compare search there would ask the Trackers twice. A Title not matched yet has no episode Parts, so its grab waits for a later poll. Grabs from before that are no rows, so a search for them would be wasted.
**Revisit if:** the engine is often slower than their download, so a missing film's row has neither side's choice.

### A search that takes nothing is why Bowerbird chose nothing
**Chose:** the search's answer becomes the cause:

| Their Release was | The row reads |
|---|---|
| among the answers | Ruled out `by` `search`, with the reason it was ruled out |
| not among them, and every Tracker answered | Not seen, on the row and on their line (`seen: false`) |
| not among them, and the search was refused or a Tracker failed | its other cause; `seen` is null |

**Over:** matching their indexer's name to one of Bowerbird's Trackers.
**Because:** whether the search listed their name is what Bowerbird can measure. It keeps a Release only they could see from reading as a fault of the choice. A Tracker that did not answer may carry it, so only a full answer says Not seen.

## Joining the two sides

### A row is joined by ids both sides hold
**Chose:** a film joins by TMDB id; an episode by its show's TVDB id with season and episode number. Consecutive episodes whose two sides name the same Releases fold into one row.
**Over:** joining by name; one row per episode.
**Because:** names differ between their metadata and ours, and these ids are in both stores. Folding makes a season pack one row instead of ten.
**Revisit if:** a show Bowerbird follows by another id than TVDB.

### A Shadow choice just before the window still counts
**Chose:** `compare_list` reads both sides from a day before `since`. A row needs a Shadow choice or a grab inside the window.
**Over:** reading only the window.
**Because:** a Shadow choice at 23:50 and a grab at 00:10 would read as theirs alone in a window that starts at midnight.
**Revisit if:** the two sides often pick more than a day apart.

## What a row says

### Two outcomes, and what differs as fields
**Chose:** a row is Matched when the latest choice and their latest grab have the same name, case aside. It is also Matched when a Job judged their Release no better than the file held (`not_upgrade`), since both sides then keep the same file. Otherwise it is Differed, and `differs` lists the release, the quality, the HDR, the Tracker, the size, or the side that chose nothing. Each cell says why:
- Theirs: their history's quality, indexer, source and score, or why they chose nothing.
- Bowerbird's: Decide's Level, its reason and what the choice replaces, or why Bowerbird chose nothing.

**Over:** four outcome words over two logs set side by side.
**Because:** the question a person has is whether the two sides matched, and if not, what differed and why. No outcome is stored: each call works it out, so changing the words needs no mapping.

### Quality differs by what both names read to
**Chose:** both Release names go through Bowerbird's Parser; their source, resolution and remux are compared.
**Over:** their Quality name against Bowerbird's Level.
**Because:** their Quality names and a Profile's Levels are different scales, and one Parser reads both names the same way. The cost: a name the Parser misreads differs falsely.

### HDR differs as its own field; codec and audio stay out
**Chose:** each line carries the HDR its name reads to. `hdr` differs when the two lines read another HDR, or one reads none. It is listed apart from `quality`.
**Over:** folding HDR into `quality`; also comparing codec and audio.
**Because:** HDR alone can be why the sides chose differently, and their Quality name does not carry it. Folded into `quality`, a row differing only by HDR would mark two equal quality words. An HDR release names its HDR, so a name with none is SDR. Names often leave out codec and audio, so a missing one says nothing.
**Revisit if:** HDR rows differ on names that leave their HDR out.

### The Tracker is matched by name
**Chose:** their indexer is Bowerbird's Tracker when either name, in letters and digits before any bracket, holds the other. A size or a Tracker only one side gives never differs, so a search's line never differs by Tracker.
**Over:** matching the site links.
**Because:** a Shadow choice keeps its Tracker id, not its link. Prowlarr names a site `Site (Prowlarr)`.
**Revisit if:** indexer names rarely hold the Tracker ids, so every row differs by Tracker.

### A name differs only by season and episode
**Chose:** `named_differs` is true when a name's season and episode cover none of the row's episodes. A pack covers its season. A name with only an Absolute number or an air date never differs.
**Over:** also comparing Absolute numbers against the Parts'.
**Because:** a row is keyed by season and episode, and the scene numbering gap is about seasons. Absolute numbers would need each Part's from the store, and anime already follows the source's. `named` still shows them, so an agent can count them by eye.
**Revisit if:** anime grabs turn out filed under another episode than their number.

### A choice's kind comes from Decide's own comparison
**Chose:** the kind, the chosen Level and Decide's reason come from the Job's latest accepted `rule chain` step for that Release. The kind reads the Levels of the comparison that covers the Part (`Comparison::covers`):

| The Part | Kind |
|---|---|
| no comparison covers it, and no file was held at the choice (`media_file::on_disk_at`) | Missing |
| no comparison covers it, and a file was held | none |
| the held file is incomplete | Missing |
| the chosen Level is above the held one, or the held file is below every Level | Higher level |
| the chosen Level is the held one or below | Same level |

**Over:** judging the held file again under today's Profile; the Job's `shadowed_over`.
**Because:** a second judging disagreed with the comparison beside it: one pack's rows read two kinds. A Profile or file change judges a waiting choice again and writes a new step, so the step is already today's reading. `shadowed_over` holds the files of the Job's latest choice only.
**Revisit if:** a step's comparison stops covering every held Part it takes.

## Why Bowerbird chose nothing

The first cause that holds is given. A kept search that would take nothing then replaces it ([its table](#a-search-that-takes-nothing-is-why-bowerbird-chose-nothing)), but a row already Not seen keeps its verdict.

| Order | Cause | When |
|---|---|---|
| 1 | Not wanted | no Title has the ids, the Want is canceled, or its Scope leaves the Part out |
| 2 | Not matched | the Want waits for a metadata match |
| 3 | Not listed | no Part has the episode yet |
| 4 | Not wanted | the Want looked for nothing better than the file held at their grab |
| 5 | Refused | one of the Part's Refusals names their Release |
| 6 | Ruled out, Choosing or Same file | a Job judged their Release |
| 7 | Ruled out | a Feed rejected their Release |
| 8 | Not listed | the Part was made after their grab |
| 9 | Not seen | none of the above; it carries a verdict |

### Not wanted is read from the Want now
**Chose:** Not wanted is read from the Want's Scope as it is now, before every other cause. A Part narrowed out of the Scope reads Not wanted because `apply_scope` skips it.
**Over:** reading what the Want was at their grab.
**Because:** the store keeps a Want's Scope, not its history. Reading it at the grab would mean replaying `title.request_canceled` and the Scope changes from the Event log. The cost: a Want canceled after their grab reads Not wanted, though Bowerbird was looking then.
**Revisit if:** people cancel a Want often after the other side grabbed it.

### A held file is judged as it was at their grab
**Chose:** a Part that held a file at their grab reads Not wanted when the Want looked for nothing better than it. The rule is wanting better (BEHAVIORS.md 2.9), from `bowerbird_engine::looks_for_better`, not the score that decides a replacement. The file is the one recorded by then that no scan had found gone and no upgrade had replaced. The Want's state and a pick are read now. This check comes before Refused, so a refused Release over a good-enough file reads Not wanted.
**Over:** a cause of its own (`good_enough`); judging the file held now.
**Because:** a common row is a film they grabbed while it was missing. The scan adopts their file after, so the file held now would read Not wanted, though Bowerbird was looking. The costs:
- A file recorded again at its own path keeps only its newest record. Before that it reads as no file, and the grab reads Not seen.
- A file that went missing before their grab and came back after loses its `gone_at`, so it reads as held at the grab.

**Revisit if:** Radarr or Sonarr often upgrade a file in place under the same name.

### A Title that came with their file was never turned away
**Chose:** Not wanted is skipped when the Title was made after their grab and its file has the size that grab imported. The causes after it apply.
**Over:** a cause of its own.
**Because:** a film they do not monitor comes in Locked with its file. Bowerbird did not know it at the grab, so it had not decided anything.

### Refused and Ruled out come from what is stored
**Chose:** `compare_list` looks up their grabbed Release by name, case aside, in the Part's Refusals and in its Jobs' `rule chain` steps. Then it looks in the Title's Feed rejects: first by their `guid` or info URL against ours, then by name. A Feed's match gives one of these reasons:
- Its Tracker is not used for the Title (`passed_over`), the source did not list the episode (`not_listed`), or its Media path was not loaded (`not_loaded`): judged when the Feed showed it.
- Any other: `release_explain`'s answer now, but only when that answer turns the Release down.

**Over:** also looking it up in `release_seen`; asking `release_explain` for a Job's Release too; matching a Feed reject by their indexer's name.
**Because:**
- A Job's stored step says why the Release lost when it was judged.
- A Feed reject keeps no verdict except those two ([wants.md](wants.md)), so only `release_explain` can answer. Those two are facts of the poll. By now the Tracker may be used for the Title, or the source may list the episode.
- `release_explain` reads the stored Title by its id, as a search does, but cannot see the Indexer. A reject it would take has no reason, since a winner's words must not read as a loss.
- The `release_seen` ids hash our Tracker id and the site's torrent id, and their history gives neither.
- Their indexer's name is theirs, not our Tracker id. A site link names the Tracker already.

**Revisit if:** their links rarely equal ours, so a name match picks another Tracker's copy.

### Not listed is read from when the Part was made
**Chose:** a row nothing else explains reads Not listed when its Title's id was made before their grab and its Part's id after. Ids sort by when they were made (`made_at`).
**Over:** a stored listing time; reading every Part as listed always.
**Because:** the store keeps no listing time, and a new field would be empty on every Part already stored. A Title made after their grab, as after the first read mostly, is judged instead: Bowerbird did not know it then. The cost: a Part made again under a new id reads the newer time.

### A Not seen row carries a verdict on their Release
**Chose:** `compare_list` judges each Not seen row's Release through `bowerbird_profiles::judge`, the path `release_explain` uses. It gives the stored Title with its aliases and Tags, the other Titles of the same name, their grab's size, the row's Part count and the file held at their grab. It judges every such row, off the store.
**Over:** a judge of Compare's own; judging only the rows served; asking a Tracker.
**Because:** one path keeps one set of rules. The held file is measured by `bowerbird_engine::held_measured`, Decide's measure: a multi-episode file's bytes split across its Parts, over its own running time when its container gives one.
**Revisit if:** a verdict and Decide disagree.

## Shadow choices and Switch to Active

### A waiting choice is judged again when what it was judged from changes
**Chose:** each round compares a waiting Shadow choice's Profile and its Parts' live files with what this process last judged it from, kept in memory.
**Over:** a stored fingerprint, which is a store change; hooks on every write of a Profile or a media file, where one missed writer leaves a stale choice; judging every choice every round.
**Because:** it reads the facts Decide reads, so no writer is missed, for one short read per choice per round. Judging runs off the store lock, and each choice writes in its own short transaction. On a release build with 100 waiting choices, a round takes 0.07 s, 0.11 s when a start judges all of them again, and 0.32 s when a saved Profile ends all of them.
**Revisit if:** that read shows in a round's time.

### Switch to Active judges the files held, not the choices waiting
**Chose:** `shadow_plan` asks `CompiledProfile::upgrade` whether a Release at the first Level's quality and target size would replace each held file. `shadow_leave` then queues, locks or skips those Titles, and drops the waiting choices over held files. The mode stays `settings_save`'s.
**Over:** a list of the waiting choices, which holds only what Trackers happened to offer so far; a rule of its own for "meets its Profile".
**Because:** the list is whole on the first day and needs no Tracker, and it cannot disagree with what Active later replaces. Language and Tracker points are the same on both sides, so they never list a file.
**Revisit if:** a Title is listed that nothing on its Trackers can improve, often enough to matter.

### Queue spaces its searches with `not_before`
**Chose:** one `title.search` Task per listed Title, `SEARCH_SPACING` apart.
**Over:** a Schedule, or a pace of its own.
**Because:** [a Task can already wait for a time](tasks.md#a-task-can-wait-for-a-time), and the list of Tasks already shows and cancels it.
**Revisit if:** a run that stays open for weeks hides other Tasks.

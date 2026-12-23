# Engine

This doc exists so that a change to how a Job runs keeps three promises: a restart repeats work but loses none, a Part never loses its file to a failed upgrade, and every choice can be explained afterward. Read it before you change a Job's Steps, what is stored between them, how files are placed, Shadow, or `title_save`. Without it, the likely mistakes are storing too much, writing a judgment that is already out of date, and stopping a placement halfway.

Three docs cover the work around a Job:

- [searching.md](searching.md): when a search starts, what it asks, and what a Feed brings.
- [downloads.md](downloads.md): progress, stuck Downloads, refusals, cancels and seeding.
- [tasks.md](tasks.md): the queue for lists of changes, moves and bulk work.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/engine-dark.svg">
  <img src="../diagrams/engine-light.svg" alt="A Job runs Search and Decide, then Fetch, then Process and Place. It is stored after each of the three, and a restart repeats only the one it stopped in. A refused Release sends the Job back to Search. In Shadow the Job stops before Fetch. When nothing fits, the Job ends failed. After Place the new file is recorded, then the old file is deleted.">
</picture>

A Job is one attempt to get a file for one or more Parts of a Title. A worker runs a round every 30 seconds, or sooner when something wakes it. Each round moves every running Job as far as it can go.

Two kinds of work are too slow for a round, so they run beside it: a Job's search, and its Process and Place. The round that finds one ended writes its result.

Between reading a Job and writing it, a person or another Job may change what the judgment was based on. So the write reads those facts again in its own transaction, and the Job judges again if one moved.

## What a Job stores

### Resume by unit, not by Step
**Chose:** a Job is stored at three points:

1. the chosen Release, after Search and Decide
2. the client's download id, after Fetch
3. the end, after Process and Place

A restart runs again the unit it stopped in. A unit's step results are written in one transaction with the state change.
**Over:** storing after every Step.
**Because:** searching again is harmless. Unpacking again reads the archives the client still holds. A unit cut short leaves no trace to explain.
**Revisit if:** a unit gets expensive to repeat, like a long unpack.

### One step result per Release in Decide
**Chose:** each Release gets one `rule chain` step result. Every Rule's Decision sits in its `detail`, rejects included, since every Rule always runs ([rules.md](rules.md)).
**Over:** one step result per Rule per Release.
**Because:** a search returns dozens of Releases, so a row per Rule buries the output of `job_get`. The reason line already names the Rules that lost it.
**Revisit if:** someone needs to query step results by Rule.

### Search and Decide steps carry typed detail
**Chose:** a typed `StepDetail` on Search and Decide step results. In `decided_by`, the same Release from another Tracker is not a rival.
**Over:** free JSON in `detail`, with a reason string per step.
**Because:** the Activity page groups Releases and says why one won. Reading that out of reasons would tie the page to their wording. The UI types are made from the schema.
**Revisit if:** Fetch, Process or Place need grouping too.

### Job filters read the body, with no index
**Chose:** the worker's round, pacing, `job_list`, Retention and the gauges filter Jobs with `json_extract` on `body`. There is no expression index.
**Over:** expression indexes on `state`, `want_id`, `seeding_since` and `updated_at`.
**Because:** with 10,000 Jobs and 100,000 step results, a `job_list` page takes 21 ms and a round's `running` 8 ms ([#616]). An index is worth it from 50 ms.
**Revisit if:** a Job query passes 50 ms. Then `CREATE INDEX IF NOT EXISTS` on the same `json_extract` expression the query uses.

## Matching comes before a Job

### Matching is not a Job Step
**Chose:** `want_search` refuses a Want that is not matched. The worker matches Wants on its own clock, outside any Job, and writes through `want::match_title`, as `want_match` does.
**Over:** a match Step at the start of every Job.
**Because:** matching writes Titles and Parts, not one attempt at a Part. With one writer of Parts, the two paths cannot disagree.

### A refused match is not a failed try
**Chose:** a match can be refused by the Metadata source's Rate limit: a pause after a 429, a Retry-After or a 5xx, a queue too long, a spent quota. It then records `refused_until` and is tried again when that ends, with no added backoff. Any answer from the source backs off as usual: an hour, doubling up to a day. The Call budget spaces the Titles a refusal held.
**Over:** the backoff for every failure, which left a first scan's shows blank for an hour after a one-minute pause ([#573]).
**Because:** a refused call asked the source nothing, and the source said when to ask again. A 5xx counts as a pause because the HTTP client already pauses the source on one. So a source that stays down is asked once per pause, not once per Title.
**Revisit if:** a source down for days keeps hundreds of attempts rewriting at every pause.

## What a Job can reach

### A missing plugin fails its Step, not the start
**Chose:** the download client is an `Option` in `Plugins`. Without one, Fetch fails and says so. With no Tracker, neither the worker nor `want_search` starts a search.
**Over:** refusing to start `serve` until both exist; starting Jobs that fail at once.
**Because:** Trackers come from Config, which can be empty at start, and `serve` must be up for a person to add them. Pacing reads Job history, where a Job that failed at once looks like a search. Wants asked for before the first Tracker would then wait for the backlog search instead of being searched at once ([#535]).

### Tests fake Indexers, so only Indexers are a plugin
**Chose:** `Plugins.indexers` is a closure over `bowerbird_indexers::Indexers::indexers`, set in `main.rs`. Profiles, media files, the Matcher and the Parsers are concrete crates the engine depends on. `bowerbird_profiles::parser::for_kind` is the one place a Kind picks its Parser, shared with `release_parse` and `release_explain`.
**Over:** one pattern for all: every piece a plugin, or every piece a direct dependency.
**Because:** the closure keeps the engine off `bowerbird_indexers` and its protocols, and tests hand it fake Indexers. The others have one implementation each and no test fakes them, so a trait would only hide it. A new piece per Kind follows the same test: a plugin if tests fake it, else a `for_kind` function.
**Revisit if:** a Kind needs a Parser or Matcher that tests must fake.

## Choosing

[choosing.md](choosing.md) holds the rule for which Release is better. These entries hold how a Job applies it.

### Among equals: the Revision, seeders, the Release id
**Chose:** `bowerbird_profiles::Rank` compares the score, then the larger size per hour. When both are equal it takes, in order:

1. the higher Revision (PROPER, REPACK)
2. more seeders, by order of magnitude
3. the lower Release id

Decide, `release_explain` and a Feed's pick all share it. `release_explain` has no Tracker, so it skips the Tracker's points.
**Over:** the first one found; exact seeder counts.
**Because:** a PROPER fixes a broken release, and a healthy torrent finishes. By magnitude, 51 seeders against 50 decides nothing. An unknown count ranks above zero, because a site may leave seeders out, while zero is a dead torrent. The id makes the same inputs always give the same pick, whichever Tracker answered first. A preferred Tracker gets points instead, and points rank above all of these.
**Revisit if:** seeders should count for more than closeness to the target.

### A Job takes every Part its Release holds
**Chose:** a Job holds a set of Parts (`job_part`). A season's missing episodes that are out are one Job, which searches for the season when there is more than one. The Job keeps the Parts its winner holds.

- When other accepted Releases hold episodes it leaves out, one more Job starts for those. It judges the same answers (`found_by`) and asks no Tracker again ([#465]). It is one Job for all of them, so two Jobs never take the same double episode.
- Otherwise they go back to `missing`.
- A Release that holds an episode a person left out is refused, unless it is a pack that upgrades held episodes of a Scope nobody narrowed (BEHAVIORS.md 4.4).
- A Release that holds an `available` Part must better it.
- A Release that replaces one Part of a multi-episode file must hold every Part of that file.

A multi-episode file is one media file row per Part. It is deleted only when no Part still lives in it.
**Over:** taking a pack over a partly skipped season and leaving the skipped episodes unplaced.
**Because:** a person picks seasons and episodes, so a pack that brings back what they left out should lose to single episodes. One rule then covers packs and multi-episode files.
**Revisit if:** a partly skipped season is often offered only as a pack, or the media file key (Media path, path, Part) gets in a rescan's way.

### A full season wins, but never for one missing episode
**Chose:** a season pack is taken only when it fills or betters at least two episodes of a season. It takes every missing episode, and of those with a file only the ones it betters.

| The episode's own Job | What the pack does |
|---|---|
| has not chosen (Search or Decide) | counts and takes the episode |
| has chosen (from Fetch on, a Shadow choice too) | leaves it and does not count it |

`job::apply` moves the Parts in the pack's own write. The Job that loses them gets a `step aside` step, and ends `canceled` when it has none left. The Feed Releases it had not judged pass to the taker as `alternatives`, to judge once it places ([#1669]). A Job whose Parts moved, or whose claim meets a Job that chose meanwhile, judges again (`job::claim_moved`).

With one episode left, the pack is ruled out and the episode waits for its own Release. A person can still take the pack by hand.
**Over:** leaving the episode to a Job that has not chosen. Every upgrade Job then picked the pack and each write was refused forever ([#1446]), and a waiting single beat the pack ([#1458]). Also over one Job per season for every ask.
**Because:** a season's download is not worth it for one episode ([#325]). A Part has at most one Job, so a pack is downloaded once. A Job that has not chosen has fetched nothing, so taking its episode costs nothing. One that has chosen may be nearly done. A file the pack does not better would be a near-identical download.
**Revisit if:** packs often arrive while singles download, or a pack that betters a season with one episode missing should be taken.

### A choice judged from old facts is dropped at the write
**Chose:** the write of a Search or Decide reads these again in its transaction:

- the Title's Profile and the Job's `choose_at` ([#397])
- what a Feed offered the Job ([#847])
- the Job's Parts, and who holds the ones it claims ([#1446])
- whether its Parts are still wanted ([#1847])

If one moved, nothing is written and the Job runs again from the top. A Feed poll writing to a choosing Job, and `title_set` judging one again, make the same check. `title_set` also compares what the Job collected ([#674]).
**Over:** holding the store across the search; handing what was found to the second judging; `title_set` replacing only what it read and keeping a Feed's later Releases unjudged.
**Because:** a search waits for Trackers outside the store, and the store has one connection. A change mid-search is rare, so a second search costs little and still goes through the Rate limit. Judging collected or Feed Releases again asks no Tracker.
**Revisit if:** Profile changes get so frequent that the repeated searches show in a Tracker's budget.

## When a search takes nothing

### A search that finds nothing again folds into the last Job
**Chose:** a Job that ends `failed` without choosing a Release replaces the previous Job, if that one held exactly the same Parts and ended the same way. The count of `searches` carries over. The earlier Job and its step results go. Each Part's `searched_at` is set when Trackers were asked or a Feed's Releases were judged. Judging collected Releases again, or finding no Tracker, is no search.
**Over:** a failed Job per search, trimmed by Retention; a search record on the Part, with no Job until something is chosen.
**Because:** the backlog search reaches such a Part about once a day, and Retention keeps every Job of a Wanted Title. So failed Jobs grew for as long as the Want lasted. Folding keeps the Job, which `job_list`, Activity and pacing already read. Any other outcome breaks the run: a choice, a Refusal, a Part let go. So a new Job always tells something new.

`searched_at` lets `want_list` say when it last looked without reading Jobs. The backlog search still paces from Job history, which also knows that a Job is running. The two can differ by a Job's run time.
**Revisit if:** people need each fruitless search's results, like when a Tracker started failing.

### A search that takes nothing stays `failed`; its outcome is read from its last step
**Chose:** the Job state stays `failed`. `want::ended_outcome` reads the newest step. A `choose` miss reads `nothing_found` or `none_fit` once a Tracker answered. Anything else reads `failed`. `job_list`, `job_get`, the Want's last attempt and the metric all ask it.
**Over:** a `nothing_found` Job state.
**Because:** folding, pacing, the backlog search and the canceled reading all key on `failed`, and a new state would touch each of them. The step already holds the facts, so older stored Jobs read right too.
**Revisit if:** something other than a page needs to filter Jobs by outcome in SQL.

### Why a Want took nothing is read from its Job's steps
**Chose:** a Decide that takes nothing records a Missed as the detail of its failed `choose` step. `want_list` and `want_get`, in the wants crate, read it from each missing Part's latest failed Job.
**Over:** a column on the Part or Want; working it out from the `judged` steps at each read.
**Because:** a folded Job keeps only its latest search's steps, so the step already is the last look. Retention keeps each Part's latest Job. Naming the best that missed needs a ranking only Decide has.

The cost: the wants crate reads the engine's tables, so its tests create every area's tables (`bowerbird_wants::testing`). It finds the detail by its serde tag `"missed"`, since it cannot see `StepDetail`. **Renaming that variant silently empties `WantDetail::missed`.**
**Revisit if:** listing Wants slows on that read per Want.

## Stopping a Job

### Cancel at a Step boundary
**Chose:** before each advance, the worker ends a Job `canceled` when its Want is canceled or every Part it holds is `skipped`. A step result says why. Its Download is let go under [its Tracker's rule](downloads.md#a-complete-download-nothing-was-placed-from-follows-its-trackers-rule). A `canceled` Job does not count as a search.
**Over:** stopping Jobs inside `want_rescope` or `want_cancel`.
**Because:** the worker already owns every Job transition and every client call. A canceled Job never searched to the end, so a Part back in its Scope is searched at once.

### A Job that stops mid-search ends; the start does not wait for the Import
**Chose:** the transaction that writes a searched Job's Decide reads `stop_reason` again. If the Job should stop, nothing is written and the next advance ends it `canceled` ([#1847]).
**Over:** a start that holds the worker until the first Import has run.
**Because:** in Shadow the first Import waits for Sonarr and Radarr to answer, which would delay every Job. It would also cover only the start, while a person can set Locked mid-search at any time.

## Process and Place

### Unpack into the Media path, then move
**Chose:** a Processor reads the Download's files where they seed. It writes what it makes into the Job's Unpack folder, at the root of the Media path the Title goes to. Place then renames each made file into the Library. It places the Download's loose files straight from the Download. [file-safety.md](file-safety.md) says when the folder is removed.
**Over:** copying the Download into a folder to unpack in; unpacking beside the archives; a folder under the state folder.
**Because:** the archives keep seeding, untouched. The Media path is the one place sure to share a filesystem with the destination, so the video is written once. Beside the archives, Bowerbird would write into a folder the client owns, often on another filesystem, and write the video twice. The state folder is usually another filesystem too. The folder is hidden, so a scan never adopts it, and a crash's leftover is removed at startup.
**Revisit if:** a Processor needs to change a Download's file rather than make new ones.

### Process and Place run apart from the round, one Job at a time
**Chose:** a Job's file work (unpack, Verify, a copy across filesystems) runs in a task of its own while the round goes on ([#1465]). One Job's file work runs at a time. Nothing about it is stored, so a restart runs Process and Place again from the top. Nothing cancels it (`want::MOVING`). If a Title is removed or a Want canceled just before, the Job still waits for the file work to end, and what it placed is recorded.
**Over:** waiting for it in the round; any number at once; aborting the task on a cancel.
**Because:** a large season pack unpacks for minutes, and every other Job stood still meanwhile. Two unpacks at once could both pass the free-space check and fill the disk together. An abort cannot stop the blocking unpack thread, and it could cut a placement between its rename and its record.
**Revisit if:** a Job with no archive waits long behind another's unpack.

### A Part with a media file stays available
**Chose:** while a Part has a live media file, every Job transition leaves it `available`. An upgrade shows as its running Job (in `job_list` and `title_get`'s `jobs`) and as Download progress on the Part.
**Over:** `searching` and `downloading` during an upgrade.
**Because:** the file is in the Library the whole time, and a failed upgrade would otherwise send the Part to `missing`.

### Retire the old file after the commit
**Chose:** the order is always:

1. the new file is placed
2. it is recorded, and the old rows are marked `replaced_by`, in one transaction
3. the old files are deleted

Every other live file of the Part is retired: a second adopted edition, and every piece of a joined film ([library.md](library.md)). A new file with the old one's name [replaces it in one rename](file-safety.md#placing-never-replaces-except-the-old-file-under-the-same-name-in-one-rename) once it is whole. Placing a film raises `videos_beside`, which names other videos in its folder that may be films.
**Over:** deleting the old file before or inside the transaction.
**Because:** a crash leaves at worst an extra file, never a Part without one. A video beside may be another film, so a person decides about it (BEHAVIORS.md 8.9).
**Revisit if:** extra files from crashes show up. A sweep over replaced rows can remove them.

### A Job keeps the ids of the files it replaced, and each file as it was
**Chose:** a Job's record lists the media files its placements replaced (`replaced`), and each one's path, Quality and size from before (`replaced_files`). A row taken over at the same path counts too. `job_list` serves these for the Title page's History, with the chosen Release's Tracker, size and Quality ([#775], [#893]).
**Over:** a `placed_by` Job id on each media file; reading the path out of a step's `reason`; a new row for a file placed under the old name; reading the Job's `release_placed` Event.
**Because:** nothing else says which Job replaced a file. The record is never trimmed, while Retention trims step results and Events. The list is written only in an upgrade, where `placed_by` would touch every media file write. An upgrade under the same name rewrites the old row, so only a copy taken first still says what was there.
**Revisit if:** a page needs, from a file, the Job that placed it.

## Shadow

### A Shadow choice is a running Job held at Fetch
**Chose:** in Shadow, a Job that reaches Fetch records `release_shadowed` once, sets `shadowed_at` and waits ([#1234]). This is the one place Shadow stops a Job. A start in Active sends the Job back to Search. Going back clears `choose_at`, so the Job searches rather than choose from a collection it no longer has. A Refusal does the same. The Event's Level is read from the Job's `rule chain` step for the choice.
**Over:** a final `shadowed` Job state; judging the choice again at Fetch for its Level.
**Because:** a running Job already holds its Parts against the backlog search, Decide and the Feeds.
**Revisit if:** the Compare page needs a Level for a choice that no step judged.

### A waiting Shadow choice takes a better Release and ends on a new file
**Chose:** a waiting choice changes in these ways ([#1237]):

- A better alternative becomes the choice at once.
- Once every Part has a file that was not there when it decided, the Job ends.
- It is judged again after a start, and when its Profile or the held file changes. If it would no longer be taken, the Job ends. A pick is not judged again.

**Over:** waiting `wait_for_better` for a better choice; ending on any live file.
**Because:** a choice downloads nothing, so a wait would only delay the Compare page. An upgrade holds a file from the start, so only a new file can end it. A file replaced at its own path counts as new only when its size changed ([library.md](library.md)). Judged alternatives are dropped, which leaves room for later ones.

The cost: each decided Job stores one list of files, Active ones too. A Part with a new file stays held until the Job's other Parts get theirs.
**Revisit if:** a waiting season pack should let go of each episode as its file appears.

## Saving a Title

### A Title is saved in one call, and its plan is the save rolled back
**Chose:** `title_save` runs its store writes (match, Tags, Scope, season deletion) in one transaction. Each part has its own savepoint, so every refusal is named at once, and one refusal stops the whole save. The plan runs the same writes and drops the transaction. Then the operations that own them do the rest, in this order:

1. the move's Tasks are queued, before anything is fetched, so no placement is in their way
2. a pick is taken
3. the Profile and Locked are set, and their search leaves the picked Parts alone
4. one last search takes only the Parts the save asked for

**Over:** the page calling each operation in turn; a plan worked out apart from the save.
**Because:** nothing should happen until Save, and calls in turn would search several times and stop halfway at a refusal. A second copy of the rules would drift from what a save does. The plan asks no Tracker: it says what will be searched for, not what will be found.
**Revisit if:** a part fails after the transaction often enough to matter. The earlier parts then stay saved.

[#325]: https://github.com/delicatematter/bowerbird/issues/325
[#397]: https://github.com/delicatematter/bowerbird/issues/397
[#465]: https://github.com/delicatematter/bowerbird/issues/465
[#535]: https://github.com/delicatematter/bowerbird/issues/535
[#573]: https://github.com/delicatematter/bowerbird/issues/573
[#616]: https://github.com/delicatematter/bowerbird/issues/616
[#674]: https://github.com/delicatematter/bowerbird/issues/674
[#775]: https://github.com/delicatematter/bowerbird/issues/775
[#847]: https://github.com/delicatematter/bowerbird/issues/847
[#893]: https://github.com/delicatematter/bowerbird/issues/893
[#1234]: https://github.com/delicatematter/bowerbird/issues/1234
[#1237]: https://github.com/delicatematter/bowerbird/issues/1237
[#1446]: https://github.com/delicatematter/bowerbird/issues/1446
[#1458]: https://github.com/delicatematter/bowerbird/issues/1458
[#1465]: https://github.com/delicatematter/bowerbird/issues/1465
[#1669]: https://github.com/delicatematter/bowerbird/issues/1669
[#1847]: https://github.com/delicatematter/bowerbird/issues/1847

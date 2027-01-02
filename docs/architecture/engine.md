# Engine

This doc exists so that a change to how a job runs keeps three promises: a restart repeats work but loses none, a part never loses its file to a failed upgrade, and every choice can be explained afterward. Read it before you change a job's steps, what is stored between them, how files are placed, shadow, or `title_update`. Without it, the likely mistakes are storing too much, writing a judgment that is already out of date, and stopping a placement halfway.

Three docs cover the work around a job:

- [searching.md](searching.md): when a search starts, what it asks, and what a feed brings.
- [downloads.md](downloads.md): progress, stuck downloads, refusals, cancels and seeding.
- [tasks.md](tasks.md): the queue for lists of changes, moves and bulk work.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/engine-dark.svg">
  <img src="../diagrams/engine-light.svg" alt="A job runs search and `decide`, then `fetch`, then `process` and `place`. It is stored after each of the three, and a restart repeats only the one it stopped in. A refused release sends the job back to search. In shadow the job stops before `fetch`. When nothing fits, the job ends failed. After `place` the new file is recorded, then the old file is deleted.">
</picture>

A job is one attempt to get a file for one or more parts of a title. A worker runs a round every 30 seconds, or sooner when something wakes it. Each round moves every running job as far as it can go.

Three kinds of work are too slow for a round, so they run beside it: a job's search, the links and file lists it asks a tracker for, and its `process` and `place`. The round that finds one ended writes its result. Work on the processor that takes more than a few milliseconds, such as hashing a torrent file or parsing a feed's names, runs on a blocking thread.

Between reading a job and writing it, a person or another job may change what the judgment was based on. So the write reads those facts again in its own transaction, and the job judges again if one moved.

## What a job stores

### Resume by unit, not by step
**Chose:** a job is stored at three points:

1. the chosen release, after search and `decide`
2. the client's download id, after `fetch`
3. the end, after `process` and `place`

A restart runs again the unit it stopped in. A unit's step results are written in one transaction with the state change.
**Over:** storing after every step.
**Because:** searching again is harmless. Unpacking again reads the archives the client still holds. A unit cut short leaves no trace to explain.
**Revisit if:** a unit gets expensive to repeat, like a long unpack.

### One step result per release in `decide`
**Chose:** each release gets one `rule chain` step result. Every rule's decision is stored in its `detail`, since every rule always runs ([rules.md](rules.md)). `job_get` serves only the rejects: a passed rule is half of a release's bytes and says nothing of why it lost.
**Over:** one step result per rule per release.
**Because:** a search returns dozens of releases, so a row per rule buries the output of `job_get`. The reason line already names the rules that lost it.
**Revisit if:** someone needs to query step results by rule.

### Search and decide steps carry typed detail
**Chose:** a typed `StepDetail` on search and decide step results. In `decided_by`, the same release from another tracker is not a rival.
**Over:** free JSON in `detail`, with a reason string per step.
**Because:** the Activity page groups releases and says why one won. Reading that out of reasons would tie the page to their wording. The UI types are made from the schema.
**Revisit if:** `fetch`, `process` or `place` need grouping too.

### Job filters read the body, with no index
**Chose:** the worker's round, pacing, `job_list`, retention and the gauges filter jobs with `json_extract` on `body`. There is no expression index.
**Over:** expression indexes on `state`, `want_id`, `seeding_since` and `updated_at`.
**Because:** with 10,000 jobs and 100,000 step results, a `job_list` page takes 21 ms and a round's `running` 8 ms. An index is worth it from 50 ms.
**Revisit if:** a job query passes 50 ms. Then `CREATE INDEX IF NOT EXISTS` on the same `json_extract` expression the query uses.

## Matching comes before a job

### Matching is not a job step
**Chose:** `title_search` refuses a want that is not matched. A [`title.lookup` task](tasks.md#a-title-not-matched-yet-has-one-titlelookup-task) matches it, outside any job.
**Over:** a match step at the start of every job.
**Because:** matching writes titles and parts, not one attempt at a part. With one writer of parts, the two paths cannot disagree.

## What a job can reach

### A missing plugin fails its step, not the start
**Chose:** the download client is an `Option` in `Plugins`. Without one, `fetch` fails and says so. With no tracker, neither the worker nor `title_search` starts a search.
**Over:** refusing to start `serve` until both exist; starting jobs that fail at once.
**Because:** trackers come from config, which can be empty at start, and `serve` must be up for a person to add them. Pacing reads job history, where a job that failed at once looks like a search. Wants asked for before the first tracker would then never get their first search.

### Tests fake trackers, so only trackers are a plugin
**Chose:** `Plugins.trackers` is a closure over `bowerbird_trackers::Trackers::trackers`, set in `main.rs`, and `Plugins.tracker_order` is one over `Trackers::points`. Profiles, media files, the matcher and the parsers are concrete crates the engine depends on. `bowerbird_profiles::parser::for_kind` is the one place a kind picks its parser, shared with `release_parse` and `release_explain`.
**Over:** one pattern for all: every piece a plugin, or every piece a direct dependency.
**Because:** the closure keeps the engine off `bowerbird_trackers` and its protocols, and tests hand it fake trackers. The others have one implementation each and no test fakes them, so a trait would only hide it. A new piece per kind follows the same test: a plugin if tests fake it, else a `for_kind` function.
**Revisit if:** a kind needs a parser or matcher that tests must fake.

## Choosing

[choosing.md](choosing.md) holds the rule for which release is better. These entries hold how a job applies it.

### A job takes every part its release holds
**Chose:** a job holds a set of parts (`job_part`). A season's missing episodes that are out are one job, which searches for the season when there is more than one. The job keeps the parts its winner holds.

- When other accepted releases hold episodes it leaves out, one more job starts for those. It judges the same answers (`found_by`) and asks no tracker again. It is one job for all of them, so two jobs never take the same double episode.
- Otherwise they go back to `missing`.
- A release that holds an episode a person left out is refused, unless it is a pack that upgrades held episodes of a scope nobody narrowed (BEHAVIORS.md 4.4).
- A release that holds an `available` part must better it.
- A release that replaces one part of a multi-episode file must hold every part of that file.

A multi-episode file is one media file row per part. It is deleted only when no part still lives in it.
**Over:** taking a pack over a partly skipped season and leaving the skipped episodes unplaced.
**Because:** a person picks seasons and episodes, so a pack that brings back what they left out should lose to single episodes. One rule then covers packs and multi-episode files.
**Revisit if:** a partly skipped season is often offered only as a pack, or the media file key (media path, path, part) gets in a rescan's way.

### A full season wins, but never for one missing episode
**Chose:** a season pack is taken only when it fills or betters at least two episodes of a season, or when it is in the client already, finished or running: that one costs no download. It takes every missing episode, and of those with a file only the ones it betters.

| The episode's own job | What the pack does |
|---|---|
| has not chosen (search or `decide`) | counts and takes the episode |
| has chosen (from `fetch` on, a shadow choice too) | leaves it and does not count it; that job keeps the pack as an alternative |

A single that downloads is one episode, so the pack is refused for it alone. Its job keeps the pack all the same (`Engine::accepted`), and judges it again once the single is placed. By then two placed episodes may want it, or another job may have it in the client. Jobs of one title share a download (`Engine::beside`).

`job::apply` moves the parts in the pack's own write. The job that loses them gets a `step aside` step, and ends `canceled` when it has none left. The feed releases it had not judged pass to the taker as `alternatives`, to judge once it places. A job whose parts moved, or whose claim meets a job that chose meanwhile, judges again (`job::claim_moved`).

With one episode left, the pack is ruled out and the episode waits for its own release. A person can still take the pack by hand.
**Over:** leaving the episode to a job that has not chosen. Every upgrade job then picked the pack and each write was refused forever, and a waiting single beat the pack. Also over one job per season for every ask.
**Because:** a season's download is not worth it for one episode. A part has at most one job, so a pack is downloaded once. A job that has not chosen has fetched nothing, so taking its episode costs nothing. One that has chosen may be nearly done, and lets its download go only for a pack its own job can claim (`job::claim_moved`). A file the pack does not better would be a near-identical download.
**Revisit if:** a pack that betters a season with one episode missing should be taken.

### A choice judged from old facts is dropped at the write
**Chose:** the write of a search or `decide` reads these again in its transaction:

- the title's profile and the job's `choose_at`
- what a feed offered the job
- the job's parts, and who holds the ones it claims
- whether its parts are still wanted

If one moved, nothing is written and the job runs again from the top. A feed poll writing to a choosing job, and a new profile judging one again, make the same check. A new profile also compares what the job collected.
**Over:** holding the store across the search; handing what was found to the second judging; a new profile replacing only what it read and keeping a feed's later releases unjudged.
**Because:** a search waits for trackers outside the store, and the store has one connection. A change mid-search is rare, so a second search costs little and still goes through the rate limit. Judging collected or feed releases again asks no tracker.
**Revisit if:** profile changes get so frequent that the repeated searches show in a tracker's budget.

## When a search takes nothing

### A search that finds nothing again folds into the last job
**Chose:** a job that ends `failed` without choosing a release replaces the previous job, if that one held exactly the same parts and ended the same way. The count of `searches` carries over. The earlier job and its step results go. Each part's `searched_at` is set when trackers were asked or a feed's releases were judged. Judging collected releases again, or finding no tracker, is no search.
**Over:** a failed job per search, trimmed by retention; a search record on the part, with no job until something is chosen.
**Because:** a person may search for such a part again and again, and retention keeps every job of a wanted title. So failed jobs grew for as long as the want lasted. Folding keeps the job, which `job_list`, Activity and pacing already read. Any other outcome breaks the run: a choice, a refusal, a part let go. So a new job always tells something new.

`searched_at` lets `title_list_wanted` say when it last looked without reading jobs. The worker still paces from job history, which also knows that a job is running. The two can differ by a job's run time.
**Revisit if:** people need each fruitless search's results, like when a tracker started failing.

### A search that takes nothing stays `failed`; its outcome is read from its last step
**Chose:** the job state stays `failed`. `want::ended_outcome` reads the newest step that is not about a cross-seed (`want::newest_step`). A `choose` miss reads `nothing_found` or `none_fit` once a tracker answered. Anything else reads `failed`. `job_list`, `job_get`, the want's last attempt and the metric all ask it.
**Over:** a `nothing_found` job state.
**Because:** folding, pacing and the canceled reading all key on `failed`, and a new state would touch each of them. The step already holds the facts.
**Revisit if:** something other than a page needs to filter jobs by outcome in SQL.

### Why a want took nothing is read from its job's steps
**Chose:** a `decide` that takes nothing records a `Missed` as the detail of its failed `choose` step. `title_list_wanted` and `title_read`, in `bowerbird-titles`, read it from each missing part's latest failed job.
**Over:** a column on the part or want; working it out from the `judged` steps at each read.
**Because:** a folded job keeps only its latest search's steps, so the step already is the last look. Retention keeps each part's latest job. Naming the best that missed needs a ranking only `decide` has.

The cost: `bowerbird-titles` reads the engine's tables, so its tests create every area's tables (`bowerbird_titles::testing`). It finds the detail by its serde tag `"missed"`, since it cannot see `StepDetail`. **Renaming that variant silently empties `WantDetail::missed`.**
**Revisit if:** listing wants slows on that read per want.

## Stopping a job

### Cancel at a step boundary
**Chose:** before each advance, the worker ends a job `canceled` when its want is canceled or every part it holds is `skipped`. A step result says why. Its download is let go under [its tracker's rule](downloads.md#a-complete-download-nothing-was-placed-from-follows-its-trackers-rule). A `canceled` job does not count as a search.
**Over:** stopping jobs inside `want::widen_in` or `title_cancel`.
**Because:** the worker already owns every job transition and every client call. A canceled job never searched to the end, so a part back in its scope is searched at once.

### A job that stops mid-search ends; the start does not wait for the import
**Chose:** the transaction that writes a searched job's `decide` reads `stop_reason` again. If the job should stop, nothing is written and the next advance ends it `canceled`.
**Over:** a start that holds the worker until the first import has run.
**Because:** in shadow the first import waits for Sonarr and Radarr to answer, which would delay every job. It would also cover only the start, while a person can set Locked mid-search at any time.

## Process and `place`

### Unpack into the media path, then move
**Chose:** a processor reads the download's files where they seed. It writes what it makes into the job's unpack folder, at the root of the media path the title goes to. Place then renames each made file into the library. It places the download's loose files straight from the download. [file-safety.md](file-safety.md) says when the folder is removed.
**Over:** copying the download into a folder to unpack in; unpacking beside the archives; a folder under the config folder.
**Because:** the archives keep seeding, untouched. The media path is the one place sure to share a filesystem with the destination, so the video is written once. Beside the archives, Bowerbird would write into a folder the client owns, often on another filesystem, and write the video twice. The config folder is usually another filesystem too. The folder is hidden, so a scan never adopts it, and a crash's leftover is removed at startup.
**Revisit if:** a processor needs to change a download's file rather than make new ones.

### Process and `place` run apart from the round, one job at a time
**Chose:** a job's file work (unpack, `verify`, a copy across filesystems) runs in a task of its own while the round goes on. One job's file work runs at a time. Nothing about it is stored, so a restart runs `process` and `place` again from the top. Nothing cancels it (`want::MOVING`). If a title is removed or a want canceled just before, the job still waits for the file work to end, and what it placed is recorded.
**Over:** waiting for it in the round; any number at once; aborting the task on a cancel.
**Because:** a large season pack unpacks for minutes, and every other job stood still meanwhile. Two unpacks at once could both pass the free-space check and fill the disk together. An abort cannot stop the blocking unpack thread, and it could cut a placement between its rename and its record.
**Revisit if:** a job with no archive waits long behind another's unpack.

### A part with a media file stays available
**Chose:** while a part has a live media file, every job transition leaves it `available`. An upgrade shows as its running job (in `job_list` and `title_read`'s `jobs`) and as download progress on the part.
**Over:** `searching` and `downloading` during an upgrade.
**Because:** the file is in the library the whole time, and a failed upgrade would otherwise send the part to `missing`.

### A download is placed only once its Profile loads
**Chose:** `profile_to_check_by` loads the title's Profile before anything is unpacked or placed. A failed load is tried again on the clock of a failed link (`LINK_TRIES`, `LINK_WAIT`): five tries, 10, 20, 40 and 80 minutes apart. The fifth refuses the release as a failed check (`verify`) and queues a search. A release a person picked is not judged by the Profile and skips this.
**Over:** placing unchecked beside the old file; a wait of its own.
**Because:** the Profile decides whether the new file is good enough and which file it replaces.
**Revisit if:** Profiles fail to load for other reasons than a broken plugin.

### Retire the old file after the commit
**Chose:** the new file is placed, then recorded, then the old one is deleted ([why](file-safety.md#retire-checks-in-the-transaction-deletes-after-the-commit)). What an upgrade deletes, and that it never deletes a second copy, is in [file-safety.md](file-safety.md#placing-and-replacing). Another video in the film's folder stays, and the next scan lists it as Duplicate file.
**Over:** deleting the old file before or inside the transaction.
**Because:** a crash leaves at worst an extra file. A video beside may be another film, so a person decides about it (BEHAVIORS.md 8.9).
**Revisit if:** extra files from crashes show up. A sweep over replaced rows can remove them.

### A job keeps the ids of the files it replaced, and each file as it was
**Chose:** a job's record lists the media files its placements replaced (`replaced`), and each one's path, quality and size from before (`replaced_files`). A row taken over at the same path counts too. `job_list` serves these for the title page's History, with the chosen release's tracker, size and quality.
**Over:** a `placed_by` job id on each media file; reading the path out of a step's `reason`; a new row for a file placed under the old name; reading the job's `title.placed` event.
**Because:** nothing else says which job replaced a file. The record is never trimmed, while retention trims step results and events. The list is written only in an upgrade, where `placed_by` would touch every media file write. An upgrade under the same name rewrites the old row, so only a copy taken first still says what was there.
**Revisit if:** a page needs, from a file, the job that placed it.

## Shadow

### A shadow choice is a running job held at `fetch`
**Chose:** in shadow, a job that reaches `fetch` records `title.shadow_matched` once, sets `shadowed_at` and waits. This is the one place shadow stops a job. A start in active sends the job back to search, [after a scan](compare.md#the-first-start-in-active-scans-before-a-job-decides). Going back clears `choose_at`, so the job searches rather than choose from a collection it no longer has. A refusal does the same. The event's level is read from the job's `rule chain` step for the choice.
**Over:** a final `shadowed` job state; judging the choice again at `fetch` for its level.
**Because:** a running job already holds its parts against other searches, `decide` and the feeds.
**Revisit if:** the Compare page needs a level for a choice that no step judged.

### A waiting shadow choice takes a better release and ends on a new file
**Chose:** a waiting choice changes in these ways:

- A better alternative becomes the choice at once.
- Once every part has a file that was not there when it decided, the job ends.
- It is judged again after a start, and when its profile or the held file changes. If it would no longer be taken, the job ends. A pick is not judged again.

**Over:** waiting `wait_for_better` for a better choice; ending on any live file.
**Because:** a choice downloads nothing, so a wait would only delay the Compare page. An upgrade holds a file from the start, so only a new file can end it. A file replaced at its own path counts as new only when its size changed ([library.md](library.md)). Judged alternatives are dropped, which leaves room for later ones.

The cost: each decided job stores one list of files, active ones too. A part with a new file stays held until the job's other parts get theirs.
**Revisit if:** a waiting season pack should let go of each episode as its file appears.

## Saving a title

### A title is saved in one call, and its plan is the save rolled back
**Chose:** `title_update` runs its store writes (match, tags, scope, season deletion) in one transaction. Each part has its own savepoint, so every refusal is named at once, and one refusal stops the whole save. The plan runs the same writes and drops the transaction. Then the operations that own them do the rest, in this order:

1. the move's tasks are queued, before anything is fetched, so no placement is in their way
2. a pick is taken
3. the profile and Locked are set, and their search leaves the picked parts alone
4. one last search takes only the parts the save asked for

**Over:** the page calling each operation in turn; a plan worked out apart from the save.
**Because:** nothing should happen until Save, and calls in turn would search several times and stop halfway at a refusal. A second copy of the rules would drift from what a save does. The plan asks no tracker: it says what will be searched for, not what will be found.
**Revisit if:** a part fails after the transaction often enough to matter. The earlier parts then stay saved.

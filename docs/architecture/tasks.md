# Tasks

This doc exists so that a long list of changes runs to its end, through restarts, without two of them touching the same file or Title at once. Read it before you add a kind of Task, change the order or the limits, or change how a move runs. Without it, the likely mistakes are a file left behind in the old Media path, two copies on one disk, and a queue stuck behind one slow Task.

A Task is one change to one Title or Media path, from a list. A Job is an attempt to get a file, and is covered in [engine.md](engine.md). How a search waits at its Trackers is in [searching.md](searching.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/tasks-dark.svg">
  <img src="../diagrams/tasks-light.svg" alt="Changes are planned first: a refused one is never queued, the rest become Tasks. The queue takes moves and removals first, then changes that search, then bulk work. A Task starts only when one of four places is free, or one of eight for a scan, no Task of its Title runs, no other Task works on files when it changes them, and fewer than three search when it searches. Otherwise it waits. A running Task ends done or failed by its handler's own rule, and a restart runs it again.">
</picture>

The queue itself is simple. It knows the order, the limits and whether a Task is alive. Everything about one kind sits in its handler (`TaskHandler` in `task_handlers.rs`): how it is planned, how it runs, and when it gives up.

| Kinds | Order | On files | Quits after |
|---|---|---|---|
| `file.move` | first | yes | 10 minutes with no byte written |
| `title.remove` | first | yes | 10 minutes |
| `file.keep`, `file.ignore` | first | `file.keep` only | no rule of their own |
| `title.set_profile`, `title.set_locked`, `file.replace` | second, they search | no | an hour |
| `media_path.scan` | last, bulk | reads them | 10 minutes with no folder or file header read |
| `title.lookup`, `title.refresh` | last, bulk | no | 30 seconds per call to the source |
| `webhook.send` | apart, by a worker of its own | no | 10 seconds |
| `title.search`, `title.search_missing`, `title.preview` | last, bulk | no | an hour |

A minute spent waiting for a Tracker's turn does not count toward the hour.

## The queue

### Tasks are their own stored queue, not Jobs
**Chose:** a list of changes becomes Tasks in table `task`. One worker runs them in order, each through its single-title operation, so each is refused and behaves in Shadow as that operation does. A run is the Tasks queued while any was waiting. The top menu's bar and its list show only the running Tasks of one run and those just ended (`TaskListOutput::progress`, `TaskListInput::in_progress`), and `Nudge::Task` tells open pages that a Task moved. At start, a running Task is queued again, so every kind's run must be safe to repeat. The searches a new Profile starts stay Jobs, and its Task waits for them.
**Over:** Tasks as a Job Stage; a queue only in memory.
**Because:** a Job has no waiting state and no order: the worker advances every running Job each round. A Profile change or a removal as a Job would show on every page that reads Jobs. Search Jobs are already the stored, paced queue for searches, so searches as Tasks would be a second one.

### A Task's handler decides when it ends; the queue only marks it alive
**Chose:** each kind, `entity.action`, has one handler in `HANDLERS`, and the queue names no kind.

- Every read of `task` rows takes only kinds with a handler, and a run counts as the kind of its first Task. So another build's kinds are never read, counted or changed.
- While a handler runs, the worker stores `last_alive_at` once a minute and waits however long it takes.
- A running Task whose mark is 30 minutes old fails as `SILENT` and frees its place. If its handler ends later, the Task stays failed.

Task times come from `TaskClock`: the wall clock at start, moved on by the runtime's clock.
**Over:** the queue giving up on a Task after a time limit; a typed enum of kinds; counting old runs again at start.
**Because:** a queue that gives up on a stalled move starts the next Task beside it, and trying it again piles up Tasks on one file. Only the handler knows what progress is. The worker marks a Task alive while it polls the handler, so a slow handler never goes silent. An old mark means a blocked thread, or an end the store did not take. Half an hour is far past any handler's own rule.

A copy stuck in the kernel cannot be stopped from user space. The move stops waiting and removes its copy folder, and the stuck thread writes on into removed files. `TaskClock` lets a test's paused clock drive the marks. A wall-clock jump while running is not followed, which only shifts marks.
**Revisit if:** a kind needs a restart rule other than queuing again.

### Up to four Tasks at once, one on files and three searching, with scans beside them
**Chose:** `take_next` starts a queued Task while these hold:

- fewer than 4 run, scans aside (`PLACES`)
- its `not_before`, if it has one, is past
- no Task of its Title runs, and none of its Title comes before it in the order (`waits_behind`)
- it changes files (`OnFiles::Changes`) and no other such Task and no scan runs
- it is a scan (`OnFiles::Scans`), fewer than 8 run (`SCANS`), and no Task that changes files runs. While a scan runs or no place is free, a queued change that waits for nothing else holds back every new scan
- it searches and fewer than 3 searches and first look-ups run (`SEARCHING_PLACES`)
- it is a first look-up and fewer than 3 of them run

A Task whose stored plan counted no search does not count as searching. One stored with no count does. While three search, `next_queued` reads only Tasks planned with none, through index `task_searches`, so a long list of searching Tasks is never walked.
**Over:** one at a time; one scan at a time; scans in the four places; one searching Task at a time; a lane per Tracker; ending a Task at its change and leaving its search to run apart; searching Tasks in every place.
**Because:** with one at a time, one Title waiting on a Tracker held up every other Title.

- One change of files at a time keeps two copies off one disk. No scan beside it keeps a scan off a half-moved folder.
- Scans only read, and different Media paths are often different disks, so together they end sooner. In places of their own they never hold up a change of a Title. A change of files waits for the scans that run, not for those queued.
- The place that searching Tasks leave free lets a move or removal go ahead of many new Profiles.
- A Task does not know its Trackers before its Jobs start, so lanes per Tracker belong to [the searches](searching.md#searches-wait-per-tracker-off-the-round).
- One Title's Tasks in order keep a lock and a Profile change, or a move and a removal, from crossing.

A Job's unpack and placement keep [their own limit of one](engine.md#process-and-place-run-apart-from-the-round-one-job-at-a-time).

### A Task can wait for a time
**Chose:** `TaskRecord::not_before` is the earliest time a Task may start. The queue skips it until then and wakes for the earliest one (`wake_at`). It holds back no other Task, not even one of its own Title, and does not count as that Title's one Task of a bulk kind. A Task stored without it starts as soon as there is a place.
**Over:** a timer per Task, or the list of what comes next, in memory.
**Because:** staggered searches run over hours, and memory is lost at a restart. After a stop, the ones overdue start as places come free, and each Tracker's limits pace them.
**Revisit if:** something needs a Task that repeats. That is a [Schedule](schedules.md).

### Run now is a mark on the Task, not a start
**Chose:** `task_run` stores `run_now` and brings a later `not_before` forward to now. `next_queued` asks `first_asked` before its own walk, under the same limits, and the search's Trackers are read first as when its time comes. `not_before` is kept, not cleared: a search put off long ago checks it, and asks nothing for a Title Locked or removed since. A Task that already waits for its Trackers is refused.
**Over:** only clearing `not_before`; starting the Task in the call.
**Because:** with only the time cleared, a bulk search still stands behind every Task queued before it. Started in the call, it would run beside the limits.

## Moves

### A move is one Task per file, and Tasks keep their own counts
**Chose:** `title_move` Apply, and a move in `task_add`, queue one Task per file of the Title's folder, through `move_tasks`. Each Task:

1. renames the file, or copies it into `.bowerbird-move-<task id>`, checks it and renames it into place
2. deletes the old copy
3. removes the old folders it emptied

The Task records the file's identity when queued, and the identity of what it placed before the rename. So a run after a restart reads its progress from the disk. The files the store holds as the Title's own go last, and until they move the Title is listed where it was (`NEWEST_FILE_MEDIA_PATH`).

Tables `task_counts` and `task_title_counts` hold the counts of each run and Title. They are written in the transaction that changes a Task. The next Task is read through index `task_state`. Runs that ended more than 30 days ago are deleted (`KEPT_SECONDS`).
**Over:** a Move to Job that copies the whole folder, then renames once; counting a run by reading its Tasks.
**Because:** a restart mid-move leaves one file in question, and each Task says which files moved and which are left. Reading a run of 20,000 Tasks whole for each next one is quadratic.
**Revisit if:** a Title with tens of thousands of files makes a Task per file slower than one copy of the folder.

### Moves are checked for room together
**Chose:** every move's plan (`task_add`, `title_move`, `title_update`) adds up the copies per destination filesystem or ZFS pool. It counts first what the queued and running Tasks have left to copy, then its own list in order. Each move that does not fit beside those before it is refused with `no_room`. A copy within one pool is left out.
**Over:** refusing the whole list; counting the room that the list's own moves and removals free.
**Because:** each plan alone reads all the free space, so copies that fit only one by one all passed, and the later ones failed while running. Within one pool each old file is deleted before the next copy starts, so a sum would refuse moves that work. Freed room is not sure, since a Download or a snapshot may hold it.
**Revisit if:** btrfs subvolumes hold Media paths. They read as separate filesystems, so copies between them are added up.

### A placement waits for a queued move, and for a move being planned
**Chose:** `start_file_work` starts nothing for a Title while a `file.move` Task of it is queued or running, or while the Title is marked `queuing`. `title_move` Apply and `task_add` set that mark under the file work's lock before the plan, and drop it once the Tasks are stored. The plan checks for a running placement before it walks the folder. So a file Task never meets a placement of its Title.
**Over:** holding the file work's lock from the plan's check until the Tasks are stored; queuing a file Task again when it meets a placement.
**Because:** a file placed between two of a move's Tasks stays behind in the old Media path. One placed while the plan walks the folder is missed by the plan. The stored Tasks say a move is under way, and survive a restart. Holding the lock through the walk would stall every round for as long as a slow disk takes to list the folder. The mark stalls only that Title.
**Revisit if:** a Title's placement must start while a long `task_add` list is planned.

## Changes that search

### A queued Profile change ends when its search has
**Chose:** `title.set_profile` runs `set_title`, then waits until no Job of its Title is yet to search (`job::searching`), read every second. A search already running counts. So after a restart it starts no second search and waits for the first. The running Task serves `searching` meanwhile. `title_set_profile` itself does not wait.

`task_add` with `plan` queues nothing and answers how many searches each Profile change starts (`Engine::profile_searches`), and the Organizer's Apply list shows the sum. It runs `search_now` in a transaction that is rolled back. A change `set_title` would refuse counts none, and its Task fails when it runs.
**Over:** the Task ending once its search Jobs exist; a search queue of its own.
**Because:** Done then means that the search ended. A list of N Profile changes also no longer starts N Titles' searches at once.
**Revisit if:** the plan's count and the Jobs Apply starts disagree. `profile_searches` copies `set_title`'s steps by hand beyond `asks_held` and `search_now`, and the tests in `profile_searches.rs` guard it.

## Bulk work

### Bulk work is Tasks of bulk kinds, which run after the rest
**Chose:** a handler marked `bulk`:

- is never taken by `task_add`, except `title.search` (`TaskHandler::added`)
- has at most one queued or running Task per kind and Title or Media path (`kind_has_task`)
- runs after every other kind

The Library scan is one `media_path.scan` Task per Media path, queued through `Engine::queue_scans` by `library_scan`, its Schedule and an added Media path. A refresh of every show is one `title.refresh` Task per show. A Task that nobody asked for has `OWN` as its `by`.

`title_refresh` of one Title stays out of the queue, since it answers with what changed.
**Over:** one Task for a whole scan; one per folder; a time limit for the whole queue.
**Because:** a Task per Media path lets a refused path fail alone and a restart resume by path, without storing walk progress per folder. Each one walks every root to follow moved files, so a scan of N paths walks N times. With a few paths that is cheap next to reading headers. A move queued during scans waits for those that run, but not for the scans after them.

A scan's quit rule counts that scan's own reads (`ReadCount`), as a scan called directly can run beside a Task's. A refresh has a limit per call and none on the whole lookup, which may make several calls and wait on the Rate limit. A paused test clock does not move while a blocking thread runs, so tests check these quit rules, not a stuck store.
**Revisit if:** one Media path's scan often holds up work a person queued. That would need a scan split per folder.

### A background Task is a run apart that no page shows
**Chose:** `TaskRecord::background` marks a Task as Bowerbird's own upkeep. A Task may have it only when all three hold:

1. Nobody asked for this one item. Run now on a Schedule asks for the run, not for each Title's Task. A Task a person or an agent starts for one Title is never background.
2. It changes nothing a person owns: no file, Download or Want, and no search at a Tracker.
3. Its failure needs nobody. It is queued again by itself (`put_off`), and what needs a person becomes a Warning.

It is set only where items come in bulk: by `task_handlers::background_refresh`, for `metadata_refresh`, and by [first look-ups](#a-title-not-matched-yet-has-one-titlelookup-task) of what a scan or an Import brought, but for a folder a person matched on the Import tab and for one asked for by itself since (`WantRecord::import_asked`). Work such a Task finds that fails the second test goes the ordinary, visible way. A new season's Parts turn `missing`, and [the first search of missing Parts](searching.md) takes them as Jobs, or as a `title.search` Task when Trackers' limits hold the search back.

Background Tasks have runs of their own, so `newest_run` and all that reads it, such as the counts, Cancel all and the four places, never meet one. The Task worker runs none. `Engine::work_background_at` takes one look-up or refresh a second, first look-ups first. `task_list` adds them after the others, and every page asks `without_background`. A run with a Title that keeps failing never ends, so its ended Tasks are deleted one by one after 30 days.
**Over:** hiding them in the UI alone, where counts by state and pages of 200 would still hold them; a table of their own; a queue in memory.
**Because:** a run on a large library is hundreds of lookups that change nothing a person would act on. In the list they would bury the Tasks a person queued, and in its four places they would hold them up. Stored, they go on after a restart. The cost: a page cannot cancel a run.
**Revisit if:** a third kind needs a pace of its own.

### A webhook is a Task the pages show, sent apart
**Chose:** `webhook.send` is an ordinary Task in the run the pages show. `Engine::send_webhooks_at` takes up to 8 together (`take_apart`), and the Task worker takes none. They count toward none of the four places. A save that drops a waiting webhook cancels its Task in the same transaction.
**Over:** the background flag; the Task worker.
**Because:** a person's own Automation asked for each one. In the four places, a slow receiver would hold up moves and searches, and a long move would hold up a webhook.
**Given up:** a run ends only once every webhook is taken, so its ended Tasks go one by one after 30 days too.

### A Title not matched yet has one `title.lookup` Task
**Chose:** once a second `Engine::queue_lookups` compares the Titles still to match (`want::to_look_up`) with the open `title.lookup` Tasks. It queues what is missing and ends what is no longer needed. It is in the background when a scan or an Import brought the Title, and visible when a person, an agent or a List asked for it. Visible ones start a second apart.

After a miss the Task is put off to the next try, which the match attempt says. When what it waits for changes, such as a new Want on an adopted Title, it is brought forward. After a cancel, the Title gets no other Task for a day, unless it is asked for again: `WantRecord::look_up_asked` holds that until the Task is queued.

A miss doubles the wait. A source that did not answer has the wait of the metadata refresh (`pacing::fault_wait`), and an answer for any Title ends it for all (`attempt::source_answered`). A `task_run` that ends the same way restores the wait it cut short.

Its Task goes before every other bulk kind and waits for no search. It counts among those that leave one of the four places free.
**Over:** queuing at each place that makes, imports or unmatches a Title; a loop per kind of Title with a call budget; a new Task per try.
**Because:** many paths leave a Title not matched, and one that forgot to queue would leave it so for good. A Task per try would fill the list with failures. The comparison is kept until a table it read changes, so an idle Library costs nothing.
**Revisit if:** the comparison is slow on a first import of a very large library.

### One search per Title of many is a bulk Task
**Chose:** `title.search` is a bulk kind that waits for its search, as `title.set_profile` does. A Tuner save with its searches on queues one for each Title it judges anew. Queue on [Switch to Active](compare.md#queue-spaces-its-searches-with-not_before) queues one for each Title listed, spaced out. The `search_again` Schedule queues one for each flagged Title (`queue_followed`), which asks no Tracker whose Feed is off and drops what the Title no longer wants when it starts. Organize's Search queues one for each picked Title through `task_add`, whose plan refuses a Title with nothing to search, so its Preview says which are left out. `task_add` refuses it without `search`, as the search is all it does. A scan queues none. A search that Trackers' limits hold back [waits in the same kind of Task](trackers.md#a-search-held-back-by-limits-waits-as-a-task).
**Over:** searching at once, outside the queue; a Task per scan.
**Because:** a large Library would otherwise start one search per Title at once. Behind the work people queue, they keep to each Tracker's pace.
**Revisit if:** these searches leave a Tracker no calls for its Feed.

`title.search_missing` is the same Task for [what is missing](searching.md#an-added-tracker-or-a-gap-queues-it). Bowerbird alone queues it.

# Tasks

This doc exists so that a long list of changes runs to its end, through restarts, without two of them touching the same file or title at once. Read it before you add a kind of task, change the order or the limits, or change how a move runs. Without it, the likely mistakes are a file left behind in the old media path, two copies on one disk, and a queue stuck behind one slow task.

A task is one change to one title or media path, from a list. A job is an attempt to get a file, and is covered in [engine.md](engine.md). How a search waits at its trackers is in [searching.md](searching.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/tasks-dark.svg">
  <img src="../diagrams/tasks-light.svg" alt="Changes are planned first: a refused one is never queued, the rest become tasks. The queue takes moves and removals first, then changes that search, then bulk work. A task starts only when one of four places is free, or one of eight for a scan, no task of its title runs, no other task works on files when it changes them, and fewer than three search when it searches. Otherwise it waits. A running task ends done or failed by its handler's own rule, and a restart runs it again.">
</picture>

The queue itself is simple. It knows the order, the limits and whether a task is alive. Everything about one kind sits in its handler (`TaskHandler` in `task_handlers.rs`): how it is planned, how it runs, and when it gives up.

The kinds and when each quits are in BEHAVIORS.md 8.43, their order in 8.39.

## The queue

### Tasks are their own stored queue, not jobs
**Chose:** a list of changes becomes tasks in table `task`. One worker runs them in order, each through its single-title operation, so each is refused and behaves in shadow as that operation does. A run is the tasks queued while any was waiting. The top menu's bar and its list show only the running tasks of one run and those just ended (`TaskListOutput::progress`, `TaskListInput::in_progress`), and `Nudge::Task` tells open pages that a task moved. At start, a running task is queued again, so every kind's run must be safe to repeat. The searches a new profile starts stay jobs, and its task waits for them.
**Over:** tasks as a job stage; a queue only in memory.
**Because:** a job has no waiting state and no order: the worker advances every running job each round. A profile change or a removal as a job would show on every page that reads jobs. Search jobs are already the stored, paced queue for searches, so searches as tasks would be a second one.

### A task's handler decides when it ends; the queue only marks it alive
**Chose:** each kind, `entity.action`, has one handler in `HANDLERS`. The queue names a kind only where an order or a limit is about it: first look-ups, searches and webhooks.

- Every read of `task` rows takes only kinds with a handler, and a run counts as the kind of its first task. So another build's kinds are never read, counted or changed.
- While a handler runs, the worker stores `last_alive_at` once a minute and waits however long it takes.
- A running task whose mark is 30 minutes old fails as `SILENT` and frees its place. If its handler ends later, the task stays failed.

Task times come from `TaskClock`: the wall clock at start, moved on by the runtime's clock.
**Over:** the queue giving up on a task after a time limit; a typed enum of kinds; counting old runs again at start.
**Because:** a queue that gives up on a stalled move starts the next task beside it, and trying it again piles up tasks on one file. Only the handler knows what progress is. The worker marks a task alive while it polls the handler, so a slow handler never goes silent. An old mark means a blocked thread, or an end the store did not take. Half an hour is far past any handler's own rule.

A copy stuck in the kernel cannot be stopped from user space. The move stops waiting and removes its copy folder, and the stuck thread writes on into removed files. `TaskClock` lets a test's paused clock drive the marks. A wall-clock jump while running is not followed, which only shifts marks.
**Revisit if:** a kind needs a restart rule other than queuing again.

### Up to four tasks at once, one on files and three searching, with scans beside them
**Chose:** `take_next` starts a queued task while these hold:

- fewer than 4 run, scans aside (`PLACES`)
- its `not_before`, if it has one, is past
- no task of its title runs, and none of its title comes before it in the order (`waits_behind`)
- it changes files (`OnFiles::Changes`) and no other such task and no scan runs
- it is a scan (`OnFiles::Scans`), fewer than 8 run (`SCANS`), and no task that changes files runs. While a scan runs or no place is free, a queued change that waits for nothing else holds back every new scan
- it searches and fewer than 3 searches and first look-ups run (`SEARCHING_PLACES`)
- it is a first look-up and fewer than 3 of them run

While three search, `next_queued` reads only tasks planned with none, through index `task_searches`, so a long list of searching tasks is never walked.
**Over:** one at a time; one scan at a time; scans in the four places; one searching task at a time; a lane per tracker; ending a task at its change and leaving its search to run apart; searching tasks in every place.
**Because:** with one at a time, one title waiting on a tracker held up every other title.

- One change of files at a time keeps two copies off one disk. No scan beside it keeps a scan off a half-moved folder.
- Scans only read, and different media paths are often different disks, so together they end sooner. In places of their own they never hold up a change of a title. A change of files waits for the scans that run, not for those queued.
- The place that searching tasks leave free lets a move or removal go ahead of many new profiles.
- A task does not know its trackers before its jobs start, so lanes per tracker belong to [the searches](searching.md#searches-wait-per-tracker-off-the-round).
- One title's tasks in order keep a lock and a profile change, or a move and a removal, from crossing.

A job's unpack and placement keep [their own limit of one](engine.md#process-and-place-run-apart-from-the-round-one-job-at-a-time).

### A task can wait for a time
**Chose:** `TaskRecord::not_before` is the earliest time a task may start. The queue skips it until then and wakes for the earliest one (`wake_at`). It holds back no other task, not even one of its own title, and does not count as that title's one task of a bulk kind. A task stored without it starts as soon as there is a place.
**Over:** a timer per task, or the list of what comes next, in memory.
**Because:** staggered searches run over hours, and memory is lost at a restart. After a stop, the ones overdue start as places come free, and each tracker's limits pace them.
**Revisit if:** something needs a task that repeats. That is a [schedule](schedules.md).

### Run now is a mark on the task, not a start
**Chose:** `task_run` stores `run_now` and brings a later `not_before` forward to now. `next_queued` asks `first_asked` before its own walk, under the same limits, and the search's trackers are read first as when its time comes. `not_before` is kept, not cleared: a search put off long ago checks it, and asks nothing for a title locked or removed since. A task that already waits for its trackers is refused.
**Over:** only clearing `not_before`; starting the task in the call.
**Because:** with only the time cleared, a bulk search still stands behind every task queued before it. Started in the call, it would run beside the limits.

## Moves

### A move is one task per file, and tasks keep their own counts
**Chose:** `title_move` Apply, and a move in `task_add`, queue one task per file of the title's folder, through `move_tasks`. Each task:

1. renames the file, or copies it into `.bowerbird-move-<task id>`, checks it and renames it into place
2. deletes the old copy
3. removes the old folders it emptied

The task records the file's identity when queued, and the identity of what it placed before the rename. So a run after a restart reads its progress from the disk. The files the store holds as the title's own go last, and until they move the title is listed where it was (`NEWEST_FILE_MEDIA_PATH`).

Tables `task_counts` and `task_title_counts` hold the counts of each run and title. They are written in the transaction that changes a task. The next task is read through index `task_state`. Ended tasks are deleted after 30 days (`KEPT_SECONDS`): a whole run once it ended, or one by one while a task of the run waits.
**Over:** a Move to job that copies the whole folder, then renames once; counting a run by reading its tasks.
**Because:** a restart mid-move leaves one file in question, and each task says which files moved and which are left. Reading a run of 20,000 tasks whole for each next one is quadratic.
**Revisit if:** a title with tens of thousands of files makes a task per file slower than one copy of the folder.

### Moves are checked for room together
**Chose:** every move's plan (`task_add`, `title_move`, `title_update`) adds up the copies per destination disk ([what one disk is](placement.md#one-disk-is-one-device-number-and-the-same-free-space)). It counts first what the queued and running tasks have left to copy, then its own list in order. Each move that does not fit beside those before it is refused with `no_room`. A copy within one pool is left out.
**Over:** refusing the whole list; counting the room that the list's own moves and removals free.
**Because:** each plan alone reads all the free space, so copies that fit only one by one all passed, and the later ones failed while running. Within one pool each old file is deleted before the next copy starts, so a sum would refuse moves that work. Freed room is not sure, since a download or a snapshot may hold it.
**Revisit if:** btrfs subvolumes hold media paths. They read as separate filesystems, so copies between them are added up.

### A placement waits for a queued move, and for a move being planned
**Chose:** `start_file_work` starts nothing for a title while a `file.move` task of it is queued or running, or while the title is marked `queuing`. `title_move` Apply and `task_add` set that mark under the file work's lock before the plan, and drop it once the tasks are stored. The plan checks for a running placement before it walks the folder. So a file task never meets a placement of its title.
**Over:** holding the file work's lock from the plan's check until the tasks are stored; queuing a file task again when it meets a placement.
**Because:** a file placed between two of a move's tasks stays behind in the old media path. One placed while the plan walks the folder is missed by the plan. The stored tasks say a move is under way, and survive a restart. Holding the lock through the walk would stall every round for as long as a slow disk takes to list the folder. The mark stalls only that title.
**Revisit if:** a title's placement must start while a long `task_add` list is planned.

## Changes that search

### A queued profile change ends when its search has
**Chose:** `title.set_profile` runs `set_title`, then waits until no job of its title is yet to search (`job::searching`), read every second. A search already running counts. So after a restart it starts no second search and waits for the first. The running task serves `searching` meanwhile. `title_set_profile` itself does not wait.

`task_add` with `plan` queues nothing and answers how many searches each profile change starts (`Engine::profile_searches`), and the organizer's Apply list shows the sum. It runs `search_now` in a transaction that is rolled back. A change `set_title` would refuse counts none, and its task fails when it runs.
**Over:** the task ending once its search jobs exist; a search queue of its own.
**Because:** Done then means that the search ended. A list of N profile changes also no longer starts N titles' searches at once.
**Revisit if:** the plan's count and the jobs Apply starts disagree. `profile_searches` copies `set_title`'s steps by hand beyond `asks_held` and `search_now`, and the tests in `profile_searches.rs` guard it.

## Bulk work

### Bulk work is tasks of bulk kinds, which run after the rest
**Chose:** a handler marked `bulk`:

- is never taken by `task_add`, except `title.search` (`TaskHandler::added`)
- has at most one queued or running task per kind and title or media path (`kind_has_task`)
- runs after every other kind

The library scan is one `media_path.scan` task per media path, queued through `Engine::queue_scans` by `library_scan`, its schedule and an added media path. A refresh of every show is one `title.refresh` task per show. A task that nobody asked for has `OWN` as its `by`.

`title_refresh` of one title stays out of the queue, since it answers with what changed.
**Over:** one task for a whole scan; one per folder; a time limit for the whole queue.
**Because:** a task per media path lets a refused path fail alone and a restart resume by path, without storing walk progress per folder. Each one walks every root to follow moved files, so a scan of N paths walks N times. With a few paths that is cheap next to reading headers. A move queued during scans waits for those that run, but not for the scans after them.

A scan's quit rule counts that scan's own reads (`ReadCount`), as a scan called directly can run beside a task's. A refresh has a limit per call and none on the whole lookup, which may make several calls and wait on the rate limit. A paused test clock does not move while a blocking thread runs, so tests check these quit rules, not a stuck store.
**Revisit if:** one media path's scan often holds up work a person queued. That would need a scan split per folder.

### A background task is a run apart that no page shows
**Chose:** `TaskRecord::background` marks a task as Bowerbird's own upkeep. A task may have it only when all three hold:

1. Nobody asked for this one item. Run now on a schedule asks for the run, not for each title's task. A task a person or an agent starts for one title is never background.
2. It changes nothing a person owns: no file, download or want, and no search at a tracker.
3. Its failure needs nobody. It is queued again by itself (`put_off`), and what needs a person becomes a warning.

It is set only where items come in bulk: by `task_handlers::background_refresh`, for `metadata_refresh`, and by [first look-ups](#a-title-not-matched-yet-has-one-titlelookup-task) of what a scan or an import brought, but for a folder a person matched on the Import tab and for one asked for by itself since or taken over by shadow after setup (`WantRecord::import_asked`). Work such a task finds that fails the second test goes the ordinary, visible way. A new season's parts turn `missing`, and [the first search of missing parts](searching.md) takes them as jobs, or as a `title.search` task when trackers' limits hold the search back.

Background tasks have runs of their own, so `newest_run` and all that reads it, such as the counts, Cancel all and the four places, never meet one. The task worker runs none. `Engine::work_background_at` takes one look-up or refresh a second, first look-ups first. `task_list` adds them after the others, and every page asks `without_background`. A run with a title that keeps failing never ends, so its ended tasks are deleted one by one after 30 days.
**Over:** hiding them in the UI alone, where counts by state and pages of 200 would still hold them; a table of their own; a queue in memory.
**Because:** a run on a large library is hundreds of lookups that change nothing a person would act on. In the list they would bury the tasks a person queued, and in its four places they would hold them up. Stored, they go on after a restart. The cost: a page cannot cancel a run.
**Revisit if:** a third kind needs a pace of its own.

### A webhook is a task the pages show, sent apart
**Chose:** `webhook.send` is an ordinary task in the run the pages show. `Engine::send_webhooks_at` keeps up to 8 at work together (`take_apart`), and the task worker takes none. They count toward none of the four places. One quits after 10 seconds. A save that drops a waiting webhook cancels its task in the same transaction.
**Over:** the background flag; the task worker.
**Because:** a person's own automation asked for each one. In the four places, a slow receiver would hold up moves and searches, and a long move would hold up a webhook.
**Given up:** a run ends only once every webhook is taken or given up, so its ended tasks go one by one after 30 days too.

### A title not matched yet has one `title.lookup` task
**Chose:** once a second `Engine::queue_lookups` compares the titles still to match (`want::to_look_up`) with the open `title.lookup` tasks. It queues what is missing and ends what is no longer needed. It is in the background when a scan or an import brought the title, and visible when a person, an agent or a list asked for it, or shadow took it over after setup. Visible ones start a second apart.

After a miss the task is put off to the next try, which the match attempt says. When what it waits for changes, such as a new want on an adopted title, it is brought forward. After a cancel, the title gets no other task for a day, unless it is asked for again: `WantRecord::look_up_asked` holds that until the task is queued.

A miss doubles the wait. A try the source's rate limit refused asked it nothing, so it doubles nothing and goes again when the pause ends. A source that did not answer has the wait of the metadata refresh (`pacing::fault_wait`), and an answer for any title ends it for all (`attempt::source_answered`). A `task_run` that ends the same way restores the wait it cut short.

Its task goes before every other bulk kind and waits for no search. It counts among those that leave one of the four places free.
**Over:** queuing at each place that makes, imports or unmatches a title; a loop per kind of title with a call budget; a new task per try.
**Because:** many paths leave a title not matched, and one that forgot to queue would leave it so for good. A task per try would fill the list with failures. The comparison is kept until a table it read changes, so an idle library costs nothing.
**Revisit if:** the comparison is slow on a first import of a very large library.

### One search per title of many is a bulk task
**Chose:** `title.search` is a bulk kind that waits for its search, as `title.set_profile` does. BEHAVIORS.md 8.43 lists what queues one. The `search_again` schedule's (`queue_followed`) asks no tracker whose feed is off, and drops what the title no longer wants when it starts. `task_add` refuses it without `search`, as the search is all it does, and its plan refuses a title with nothing to search.
**Over:** searching at once, outside the queue; a task per scan.
**Because:** a large library would otherwise start one search per title at once. Behind the work people queue, they keep to each tracker's pace.
**Revisit if:** these searches leave a tracker no calls for its feed.

`title.search_missing` is the same task for [what is missing](searching.md#an-added-tracker-or-a-gap-queues-it). Bowerbird alone queues it.

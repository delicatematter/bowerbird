# Schedules

### Schedules are a fixed list; the Engine's pacing is not one
**Chose:** a Schedule is work a person would time, switch off or run now: `new_releases`, `missing_search`, `library_scan`, `title_refresh`, `pruning`, `watch_sync`, `certificate`. The list is fixed (`SCHEDULE_DEFAULTS` in bowerbird_engine::schedules); nobody adds one. The worker round, Media path probes, adopted and pending-Want matching with their back-off, the backlog search's rate and catch-up, seeding ends, sink and download-client polls, and Tracker rate limits stay inside the Engine; Shadow's Compare poller, outside the Engine, is its own loop too.
**Over:** every timer loop a Schedule, or a cron-like list anyone can add to.
**Because:** the Engine's loops pace each other and back off on failure; a person retiming them could only break that. Each is one job with a clear result to show (`outcome`).
**Revisit if:** an Engine loop gets a "run now" ask; give it a Schedule rather than a setting.

### One `new_releases` for every Tracker
**Chose:** `new_releases` polls every Tracker's Feed at each run. The Tracker's Rate limit bounds the requests.
**Over:** a Schedule per Tracker.
**Because:** Schedules are fixed and Trackers are Config. A slow tracker says so in its own Rate limit.

### `missing_search` skips when every Tracker has a Feed
**Chose:** an on-time run that finds a usable Feed on every Tracker does nothing (`skipped: every Tracker has a Feed`); `schedule_run` and the first Tracker's run always search. With no Tracker neither runs (`no Tracker`): a search would ask nobody. A run sets a threshold in memory: a missing Part last searched before the run started is due, and the worker starts them at its own pace.
**Over:** queueing every missing Part at each run.
**Because:** engine.md's "Follow Feeds" decision: with Feeds, timed searches only cost requests. The threshold is lost on restart; the next run sets it again.

### The first Tracker on starts `missing_search` once
**Chose:** when no Tracker is on and then one is, `Schedules` starts `missing_search`'s own run, with `cause` `first_tracker`. It searches like `schedule_run` but moves the next run on like an on-time one. The edge is read against the Tracker set the process started with, in memory: a restart or a second Tracker starts nothing. An off Schedule stays off.
**Over:** a search outside the Schedule; leaving it to the next daily run (#1910's call, reversed in #2216); a stored flag.
**Because:** one code path keeps the grouping, the pacer and the page's Last run. Moving the next run keeps the day from being searched twice. Never-searched Parts were already searched at once; the run adds the Parts searched before, under a Tracker since gone, and shows the run.
**Revisit if:** another event should start a Schedule; then `RunCause` grows, not a second trigger.

### A stale Last run is marked on the page, not run again
**Chose:** the Schedules page strikes through `missing_search`'s "no Tracker" once `tracker_list` lists one, and shows a Media path's scan newer than `library_scan`'s last run in its place.
**Over:** recording a Library scan as a `library_scan` run.
**Because:** #1910. "no Tracker" still stands while `missing_search` is off. A scan of one Media path is not the Schedule's run of all, and `media_path_list` already serves each scan.
**Revisit if:** another outcome goes stale before its next run; then `schedule_list` should mark it.

### `certificate` and `watch_sync` follow their feature (#2936)
**Chose:** each is on exactly while its feature is set up: Let's Encrypt for `certificate`, a Jellyfin or Plex with Sync watch data for `watch_sync`. `ScheduleDefault::follows` names the feature; the binary answers whether it is on, read at every look. A change moves the row: on counts the next run from then, off clears it. `schedule_set` refuses the switch with a field error; `when` stays editable. A feature turned off runs `watch_sync` once to clear the plays it kept. `certificate` defaults to once a day.
**Over:** a stored switch the person sets; a Schedule on with nothing to do.
**Because:** a switch that can disagree with the feature only misleads; the checkbox follows it. Once a day is enough, renewing a third of a lifetime before the end (9.44); a failed request still backs off by its own rule.

### Kept in the store; defaults only seed it
**Chose:** each Schedule's on/off, `when` and next run are rows in the database (`schedule`), with its last 10 runs (`schedule_run`). A row missing at start is seeded from `SCHEDULE_DEFAULTS`. `schedule_set` changes it at once, no restart.
**Over:** Schedules as Config items, settings read every start, or a settings key per default.
**Because:** people and agents change them while it runs, as with Warnings; Config is the user's files and settings are read once. A default only seeds the store, so a saved one would change nothing.
**Revisit if:** operators want Schedules in Git; then a Config kind, with `schedule_set` writing it.

### Every Span
**Chose:** a Schedule's `when` is a Span of at least `1m` (`15m`, `6h`, `1d`; [settings.md](settings.md#a-length-of-time-is-a-span-no-key-names-its-unit)), and its next run is the last run's start plus that. No time of day, no weekday, no UTC offset.
**Over:** keeping `daily` and `weekly` beside `every`; `{every: N, unit}`, which older builds stored and which still reads.
**Because:** the project asked for one way to read every row. The cost: a daily job has no fixed hour. Running, it slips by at most a second a run (a run starts up to a second after due and the next counts from there), about six minutes a year for a daily one; a restart before it is due moves nothing. Down past it, it runs once at start and its hour moves to then. Run now runs one off-schedule without moving it; turning it on or retiming it counts from then.
**Revisit if:** something needs a fixed hour of the day.

### No overlap, one catch-up, run now regardless
**Chose:** a Schedule running is not started again: `schedule_run` answers Conflict and an on-time run waits. Due while Bowerbird was down, it runs once at start and its next run counts from then. An off Schedule never runs by itself; `schedule_run` runs it and leaves it off. A new Schedule runs at first start.
**Over:** queueing a second run, or replaying every missed slot.
**Because:** each Schedule's work covers everything due, so a second run or a replay does the same work twice.

### Run now answers as the run starts
**Chose:** `schedule_run` answers the run as started. Its end is read from `schedule_list` (the last run) or its `schedule_ran` Event.
**Over:** answering once the run ends.
**Because:** a library scan of a real library takes minutes, longer than an MCP call waits (#1524). The cost: a caller who wants the result reads it again.

### Runs are kept apart in memory
**Chose:** `Schedules` holds the runs going on, by name; a second run of one is refused. At start, before any run, every unfinished run in the store is ended `interrupted: Bowerbird stopped`.
**Over:** an OS lock file per Schedule, or a lease row with a heartbeat.
**Because:** only `serve` opens the store (#520), so no other process can be running one.
**Revisit if:** a second process opens the store.

### An Event only for a run that did something
**Chose:** a run that failed or changed something logs `schedule_ran` with its `outcome`, except `pruning`, which logs `history_pruned` when it pruned and nothing otherwise ([wants.md](wants.md)); one whose `Outcome` says `nothing` only writes its `schedule_run` row, which the Schedules page shows as its last run, and sends a `schedule` Nudge so an open page re-reads. A `new_releases` match starts a Job, which logs its own. `schedule_set` logs `schedule_changed`.
**Over:** an Event for every run.
**Because:** `new_releases` alone ran 96 times a day, burying Activity in runs that changed nothing. The table keeps the last 10 runs, so the history of a Schedule that mostly does nothing is short but its last run is always there.
**Revisit if:** someone needs proof such a Schedule ran on a given day.

### A new Feed starts `new_releases` at once ([#2636](https://github.com/delicatematter/bowerbird/issues/2636))
**Chose:** each look compares the Trackers whose Feed is on with the last look; one more starts `new_releases` at once. The first look after a start counts every Feed as new.
**Over:** reading the one new Feed from the save itself; a run at every Tracker save.
**Because:** `new_releases` keeps one run at a time, so a read at once never overlaps a timed one and a Feed's cursor is read by one pass. An edit that adds no Feed costs the site nothing. A start costs one Feed read per Tracker.
**Revisit if:** restarts come often enough that their Feed reads count against a site's limit.

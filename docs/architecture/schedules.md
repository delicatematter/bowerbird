# Schedules

### Five built-in Schedules; the Engine's pacing is not one
**Chose:** a Schedule is work a person would time, switch off or run now: `feed_poll`, `missing_search`, `library_scan`, `title_refresh`, `retention`. The list is fixed (`BUILT_IN` in bowerbird-schedules); nobody adds one. The worker round, Root probes, adopted and pending-Want matching with their back-off, the comb's rate and catch-up, seeding ends, sink and download-client polls, and Indexer rate limits stay inside the Engine.
**Over:** every timer loop a Schedule, or a cron-like list anyone can add to.
**Because:** the Engine's loops pace each other and back off on failure; a person retiming them could only break that. The five are each one job with a clear result to show (`outcome`), and each replaced a setting that already said how often.
**Revisit if:** an Engine loop gets a "run now" ask; give it a Schedule rather than a setting.

### One `feed_poll` for every Indexer; an Indexer's own interval is a floor
**Chose:** `feed_poll` polls every Indexer's Feed at each run, except one polled within its own `feed_interval_minutes`. The Indexer's rate limit still bounds the requests.
**Over:** a Schedule per Indexer.
**Because:** Schedules are fixed and Indexers are Config. A slow tracker still says so in its own item.

### `missing_search` skips when every Indexer has a Feed
**Chose:** an on-time run that finds a usable Feed on every Indexer does nothing (`skipped: every Indexer has a Feed`); `schedule_run` always searches. A run sets a threshold in memory: a missing Part last searched before the run started is due, and the worker starts them at its own pace.
**Over:** queueing every missing Part at each run.
**Because:** engine.md's "Follow Feeds" decision: with Feeds, timed searches only cost requests. The threshold is lost on restart; the next run sets it again.

### Kept in the store; defaults from settings
**Chose:** each Schedule's on/off, `when` and next run are rows in the database (`schedule`), with its last 10 runs (`schedule_run`). A row missing at start is seeded from `BUILT_IN`, overridden by `schedules.defaults.<name>` (`on`, `when`) in settings. `schedule_set` changes it at once, no restart. The old interval settings (`indexers.feed_interval_minutes`, `indexers.search_interval_hours`, `engine.refresh_interval_hours`, `engine.ended_refresh_interval_hours`, Library `scan_interval_hours`) are refused at load with a message naming the Schedule (`SettingsSection::MOVED`, `ConfigKind::MOVED`).
**Over:** Schedules as Config items, or as settings read every start.
**Because:** people and agents change them while it runs, as with Warnings; Config is the user's files and settings are read once. A default only seeds: changing it later moves nothing already stored, so a test or playground setup sets it before first start.
**Revisit if:** operators want Schedules in Git; then a Config kind, with `schedule_set` writing it.

### Every N minutes, hours or days
**Chose:** a Schedule's `when` is `{every: N, unit: minutes|hours|days}`, N a whole number from 1, and its next run is the last run's start plus that. No time of day, no weekday, no UTC offset.
**Over:** keeping `daily` and `weekly` beside `every`; a duration string such as `6h`, which no other setting uses (they put the unit in the key, `*_hours`).
**Because:** the project asked for one way to read every row. The cost: a daily job has no fixed hour. Running, it slips by at most a second a run (a run starts up to a second after due and the next counts from there), about six minutes a year for a daily one; a restart before it is due moves nothing. Down past it, it runs once at start and its hour moves to then. Run now runs one off-schedule without moving it; `schedule_set` with `next_run_at` moves it.
**Revisit if:** something needs a fixed hour of the day.

### No overlap, one catch-up, run now regardless
**Chose:** a Schedule running is not started again: `schedule_run` answers Conflict and an on-time run waits. Due while Bowerbird was down, it runs once at start and its next run counts from then. An off Schedule never runs by itself; `schedule_run` runs it and leaves it off. A new Schedule runs at first start, as the loops it replaced did.
**Over:** queueing a second run, or replaying every missed slot.
**Because:** each Schedule's work covers everything due, so a second run or a replay does the same work twice.

### A lock file per Schedule keeps runs apart across processes
**Chose:** a run holds an OS lock on `<database>-<schedule>.lock`, taken without waiting (`File::try_lock`). Taken elsewhere, `schedule_run` answers Conflict and an on-time run waits; a run still going in another process shows in `running_since`. An unfinished run whose lock is free belonged to a process that died: it is ended `interrupted: Bowerbird stopped` when `serve` starts or the Schedule next runs.
**Over:** routing the CLI's `schedule_run` to `serve`, refusing it while `serve` is up, or a lease row in the database with a heartbeat.
**Because:** the store already leans on SQLite's file locks for one writer at a time, and an OS lock is released however its holder exits, so no heartbeat or expiry to tune. The CLI keeps working without `serve`, and beside it for every other Schedule.
**Revisit if:** the database moves to a filesystem without working locks; SQLite breaks there too.

### An Event only for a run that did something
**Chose:** a run that failed or changed something logs `schedule_ran` with its `outcome`; one that did nothing (`Outcome::nothing`) only writes its `schedule_run` row, which the Schedules page shows as its last run, and sends a `schedule` Nudge so an open page re-reads. A `feed_poll` match starts a Job, which logs its own. `schedule_set` logs `schedule_changed`.
**Over:** an Event for every run.
**Because:** `feed_poll` alone ran 96 times a day, burying Activity in runs that changed nothing. The table keeps the last 10 runs, so the history of a Schedule that mostly does nothing is short but its last run is always there.
**Revisit if:** someone needs proof such a Schedule ran on a given day.

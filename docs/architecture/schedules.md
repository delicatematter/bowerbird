# Schedules

This doc exists to keep two kinds of timer apart: the few a person can change, and the many that only the engine may. Read it before you add a timer, change when a schedule runs, or change what a run records. Without it, the likely mistakes are a setting that breaks the engine's own pacing, the same work done twice after a restart, and an Activity page full of runs that changed nothing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/schedules-dark.svg">
  <img src="../diagrams/schedules-light.svg" alt="A schedule starts when it is due, when a person presses Run now, or when something it follows changes, like a new feed. A schedule that is off starts only by Run now. One that already runs is not started again. The next run then counts from this start, and the work runs. Every run is kept in the store, and only a run that failed or changed something logs an event.">
</picture>

A schedule is recurring work with a name, a length of time between runs, and an outcome to show:

| Schedule | Default | What it does |
|---|---|---|
| `new_releases` | 15m | reads every tracker's feed |
| `search_again` | 1d | queues a `title.search` task for each title flagged `search_again` whose download is done and whose media path is loaded |
| `stuck_downloads` | 1h | cancels each [stuck](downloads.md#a-stuck-download-is-canceled-by-a-schedule) download |
| `library_scan` | 6h | finds files added or removed outside Bowerbird |
| `enumerate` | 4h | runs the automations of `title.enumerated` and `season.enumerated` on every title and season |
| `metadata_refresh` | 1h, fixed | queues a lookup of each title whose facts are too old |
| `pruning` | 1d | deletes old events and finished jobs |
| `watch_sync` | 6h | reads what was watched; follows its feature |
| `certificate` | 1d | gets and renews the certificate; follows its feature |
| `prowlarr_sync` | 1h | makes the trackers match Prowlarr's sites; follows its feature |
| `list_sync` | 1h | asks for what is new on each list; follows its feature |

A loop looks at them at least once a minute and starts what is due.

## What is a schedule

### Schedules are a fixed list; the engine's pacing is not one
**Chose:** a schedule is work a person would time, switch off or run now. The list is fixed (`SCHEDULE_DEFAULTS`), and nobody adds one. These stay inside the engine:

- the worker round and the media path probes
- the pace of background tasks and webhooks, and the backoff of first look-ups
- the approval of what stays marked for cleanup
- the spacing of searches
- seeding ends, and polls of the download client and sinks
- trackers' rate limits

Shadow's Compare poller is a loop of its own, outside the engine.
**Over:** every timer a schedule, or a list like cron that anyone can add to.
**Because:** the engine's loops pace each other and back off on failure, so retiming one could only break that. Each schedule is one job with a clear result to show (`outcome`).
**Revisit if:** people ask to run an engine loop now. Then give it a schedule rather than a setting.

### Kept in the store; defaults only seed it
**Chose:** each schedule's on or off, `when` and next run are a row in `schedule`, with its last 10 runs in `schedule_run`. A row missing at start is filled from `SCHEDULE_DEFAULTS`. `schedule_set` changes it at once, with no restart.
**Over:** schedules as config items; settings read at every start; a settings key per default.
**Because:** people and agents change them while Bowerbird runs. A default only seeds the store, so saving a new default would change nothing.
**Revisit if:** people want schedules in Git. Then a config kind, with `schedule_set` writing it.

### `certificate`, `watch_sync`, `prowlarr_sync` and `list_sync` follow their feature
**Chose:** each is on exactly while its feature is set up (BEHAVIORS.md 3.7). `ScheduleDefault::follows` names the feature, and the binary answers at every look whether it is on. Turning the feature on runs the schedule at once. Turning Sync watch data off runs `watch_sync` once more, to clear the plays it kept. Every save of the Prowlarr connection runs `prowlarr_sync`, and it stays on until no tracker is Prowlarr's. Every save of an enabled list runs `list_sync`.
**Over:** a stored switch a person sets; a schedule that is on with nothing to do.
**Because:** a switch that can disagree with its feature only misleads. Once a day is enough for a certificate, which renews a third of its lifetime before the end (BEHAVIORS.md 9.44). A failed request backs off by its own rule.

### `metadata_refresh` is fixed
**Chose:** it is always on, every hour. `ScheduleDefault::fixed` says so, and `schedule_set` refuses a change to it. Run now starts the same run early.
**Over:** a switch and a `when` like the others.
**Because:** how often a title is looked up is decided by [the age of its facts](metadata.md#every-filled-title-is-looked-up-again-by-its-release-date), not by how often the schedule looks. A rarer look only makes facts stale, and TMDB's terms cap their age.

## When a run starts

### Every span
**Chose:** `when` is a [span](settings.md#a-length-of-time-is-a-span-no-key-names-its-unit) of at least `1m`. The next run is the last run's start plus that. There is no time of day, weekday or UTC offset.
**Over:** `daily` and `weekly` beside `every`.
**Because:** every row then reads the same way. The cost: a daily job has no fixed hour.

- It slips by up to a second a run, about six minutes a year.
- A restart before it is due moves nothing. When it came due while Bowerbird was down, it runs at start or an hour later ([below](#no-overlap-one-catch-up-run-now-only-starts-early)), and its hour moves to then.
- Run now, turning it on and retiming it all count the next run from then, unless a run is [promised](#no-overlap-one-catch-up-run-now-only-starts-early).

**Revisit if:** something needs a fixed hour of the day.

### No overlap, one catch-up, Run now only starts early
**Chose:**

- A schedule that runs is not started again. `schedule_run` answers Conflict, and an on-time run waits.
- A schedule that could cancel, delete or pass over something only because a tracker, the download client, a disk or Bowerbird was down starts no sooner than an hour after a launch (`ScheduleDefault::waits_at_launch`, `LAUNCH_WAIT`). That is `stuck_downloads` and `search_again`. The hour is fixed, whatever its `when`.
- Any other schedule due while Bowerbird was down, or new, runs once at start.
- An off schedule never runs by itself, but for a run asked for by hand that waits. `schedule_run` runs it and leaves it off.
- Run now does what the run on time would do then. A `Run` does not say who asked for it, so no work can treat the two apart. One that has to wait gets `Run::waits_until`, or knows its own back-off, and ends as `waiting until <time>` (`Outcome::waiting`). The schedule then runs at that time, off or on: `ScheduleRecord::promised` keeps a save, a switched feature and a launch from moving it.

**Over:** queuing a second run; running every missed slot; waiting at launch for every schedule; waiting one `when`, where a scan put off 6 hours at each restart might never run.
**Because:** each run covers everything due, so a second one does the same work twice. A download client that started with Bowerbird has an hour to go on before a download is judged stuck. The scan queued at the start has the hour to find a disk that is back; `search_again` run before it would pass over that disk's titles for another day. The others cancel no download and delete no media file at a launch:

- `library_scan` finds what was added or removed while Bowerbird was down. It changes nothing on a media path that is not loaded ([library.md](library.md#the-unmounted-disk-guard-refuses-one-media-path-not-the-scan)), as a disk not mounted yet is.
- `watch_sync` keeps the plays it has when a Jellyfin or Plex does not answer.
- `prowlarr_sync` changes nothing unless Prowlarr gives its whole list.
- `list_sync` changes nothing for a list that does not answer.
- `metadata_refresh` keeps what is stored when a lookup fails.
- `pruning` goes by age, and keeps the events a sink has not read.

**Revisit if:** restarts come more often than every hour, so stuck downloads are never canceled and flagged titles never searched.

### A new feed starts `new_releases` at once
**Chose:** each look compares the trackers whose feed is on with the last look. One more starts `new_releases` at once. The first look after a start counts every feed as new.
**Over:** reading the one new feed from the save itself; a run at every tracker save.
**Because:** `new_releases` keeps one run at a time, so a run at once never overlaps a timed one, and one pass reads a feed's cursor. An edit that adds no feed costs the site nothing. A start costs one feed read per tracker.
**Revisit if:** restarts come so often that their feed reads count against a site's limit.

## What each run does

### One `new_releases` for every tracker
**Chose:** each run polls every tracker's feed, and each tracker's rate limit bounds the requests.
**Over:** a schedule per tracker.
**Because:** schedules are fixed and trackers are config. A slow tracker says so in its own rate limit.

The names of two removed schedules, `ScheduleName::MissingSearch` and `TitleRefresh`, stay so that stored rows and events read. `schedule_list` leaves them out.

### `enumerate` walks every title in the run itself
**Chose:** one short transaction for each title, with no task. A restart ends the run, and the next one starts over. Its two triggers are no events, and the last runs of the automations are noted once for the whole pass.
**Over:** a task for each title; one transaction for all.
**Because:** 700 titles would make 4,200 task rows a day, and one transaction would hold up every other write.

## What a run records

### Run now answers as the run starts
**Chose:** `schedule_run` answers the run as started. Its end is read from `schedule_list`, or from its `schedule.ran` event.
**Over:** answering once the run ends.
**Because:** a scan of a large library takes minutes, longer than an MCP call waits. The cost: a caller who wants the result reads it again.

### Runs are kept apart in memory
**Chose:** `Schedules` holds the runs going on, by name, and refuses a second run of one. At start, before any run, every unfinished run in the store ends as `interrupted: Bowerbird stopped`.
**Over:** an OS lock file per schedule; a lease row with a heartbeat.
**Because:** only `serve` opens the store, so no other process can be running one.
**Revisit if:** a second process opens the store.

### An event only for a run that did something
**Chose:** a run that failed or changed something logs `schedule.ran` with its `outcome`. One whose `Outcome` says `nothing` writes only its `schedule_run` row, and sends a `schedule` nudge so an open page reads again. A `new_releases` match starts a job, which logs its own events. `metadata_refresh` logs none unless it fails: what a lookup changes logs its own. `schedule_set` logs `schedule.changed`.
**Over:** an event for every run.
**Because:** `new_releases` alone runs 96 times a day, which buried Activity in runs that changed nothing. The cost: only the last 10 runs of such a schedule can be seen.
**Revisit if:** someone needs proof that such a schedule ran on a given day.

### A stale Last run is marked on the page, not run again
**Chose:** the Schedules page shows a media path's scan newer than `library_scan`'s last run in that run's place.
**Over:** recording every library scan as a `library_scan` run.
**Because:** a scan of one media path is not the schedule's run of all, and `media_path_list` already serves each scan.
**Revisit if:** another outcome goes stale before its next run. Then `schedule_list` should mark it.

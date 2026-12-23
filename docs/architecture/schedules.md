# Schedules

This doc exists to keep two kinds of timer apart: the few a person can change, and the many that only the Engine may. Read it before you add a timer, change when a Schedule runs, or change what a run records. Without it, the likely mistakes are a setting that breaks the Engine's own pacing, the same work done twice after a restart, and an Activity page full of runs that changed nothing.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../diagrams/schedules-dark.svg">
  <img src="../diagrams/schedules-light.svg" alt="A Schedule starts when it is due, when a person presses Run now, or when something it follows changes, like a new Feed. A Schedule that is off starts only by Run now. One that already runs is not started again. The next run then counts from this start, and the work runs. Every run is kept in the store, and only a run that failed or changed something logs an Event.">
</picture>

A Schedule is recurring work with a name, a length of time between runs, and an outcome to show:

| Schedule | Default | What it does |
|---|---|---|
| `new_releases` | 15m | reads every Tracker's Feed |
| `missing_search` | 1d | searches for what is missing, if a Feed's last poll failed |
| `needs_upgrading` | 1d | searches again for each Title flagged `needs_upgrading` whose Download is done |
| `library_scan` | 6h | finds files added or removed outside Bowerbird |
| `title_refresh` | 1d | looks Titles up again |
| `pruning` | 1d | deletes old Events and finished Jobs |
| `watch_sync` | 6h | reads what was watched; follows its feature |
| `certificate` | 1d | gets and renews the certificate; follows its feature |

A loop looks at them at least once a minute and starts what is due.

## What is a Schedule

### Schedules are a fixed list; the Engine's pacing is not one
**Chose:** a Schedule is work a person would time, switch off or run now. The list is fixed (`SCHEDULE_DEFAULTS`), and nobody adds one. These stay inside the Engine:

- the worker round and the Media path probes
- matching of adopted Titles and pending Wants, with its backoff
- the backlog search's rate and catch-up
- seeding ends, and polls of the download client and sinks
- Trackers' Rate limits

Shadow's Compare poller is a loop of its own, outside the Engine.
**Over:** every timer a Schedule, or a list like cron that anyone can add to.
**Because:** the Engine's loops pace each other and back off on failure, so retiming one could only break that. Each Schedule is one job with a clear result to show (`outcome`).
**Revisit if:** people ask to run an Engine loop now. Then give it a Schedule rather than a setting.

### Kept in the store; defaults only seed it
**Chose:** each Schedule's on or off, `when` and next run are a row in `schedule`, with its last 10 runs in `schedule_run`. A row missing at start is filled from `SCHEDULE_DEFAULTS`. `schedule_set` changes it at once, with no restart.
**Over:** Schedules as Config items; settings read at every start; a settings key per default.
**Because:** people and agents change them while Bowerbird runs. A default only seeds the store, so saving a new default would change nothing.
**Revisit if:** people want Schedules in Git. Then a Config kind, with `schedule_set` writing it.

### `certificate` and `watch_sync` follow their feature
**Chose:** each is on exactly while its feature is set up: Let's Encrypt for `certificate`, a Jellyfin or Plex with Sync watch data for `watch_sync` ([#2936]). `ScheduleDefault::follows` names the feature, and the binary answers at every look whether it is on. `schedule_set` refuses the switch with a field error, while `when` stays editable. Turning the feature on runs the Schedule at once. Turning Sync watch data off runs `watch_sync` once more, to clear the plays it kept.
**Over:** a stored switch a person sets; a Schedule that is on with nothing to do.
**Because:** a switch that can disagree with its feature only misleads. Once a day is enough for a certificate, which renews a third of its lifetime before the end (BEHAVIORS.md 9.44). A failed request backs off by its own rule.

## When a run starts

### Every Span
**Chose:** `when` is a [Span](settings.md#a-length-of-time-is-a-span-no-key-names-its-unit) of at least `1m`. The next run is the last run's start plus that. There is no time of day, weekday or UTC offset.
**Over:** `daily` and `weekly` beside `every`; `{every: N, unit}`, which older builds stored and which still reads.
**Because:** every row then reads the same way. The cost: a daily job has no fixed hour.

- It slips by up to a second a run, about six minutes a year.
- A restart before it is due moves nothing. When it came due while Bowerbird was down, it runs at start, and its hour moves to then.
- Run now, turning it on and retiming it all count the next run from then.

**Revisit if:** something needs a fixed hour of the day.

### No overlap, one catch-up, Run now regardless
**Chose:**

- A Schedule that runs is not started again. `schedule_run` answers Conflict, and an on-time run waits.
- Due while Bowerbird was down, it runs once at start.
- An off Schedule never runs by itself. `schedule_run` runs it and leaves it off.
- A new Schedule runs at first start.

**Over:** queuing a second run; running every missed slot.
**Because:** each run covers everything due, so a second one does the same work twice.

### A new Feed starts `new_releases` at once
**Chose:** each look compares the Trackers whose Feed is on with the last look. One more starts `new_releases` at once ([#2636]). The first look after a start counts every Feed as new.
**Over:** reading the one new Feed from the save itself; a run at every Tracker save.
**Because:** `new_releases` keeps one run at a time, so a run at once never overlaps a timed one, and one pass reads a Feed's cursor. An edit that adds no Feed costs the site nothing. A start costs one Feed read per Tracker.
**Revisit if:** restarts come so often that their Feed reads count against a site's limit.

### The first Tracker on starts `missing_search` once
**Chose:** when no Tracker is on and then one is, `missing_search` runs with `cause` `first_tracker` ([#2216]). It searches as `schedule_run` does. The change is read against the Trackers the process started with, in memory, so a restart or a second Tracker starts nothing. An off Schedule stays off.
**Over:** a search outside the Schedule; leaving it to the next daily run; a stored flag.
**Because:** one path keeps the grouping, the pacing and the page's Last run. The next run counts from this one, so the day is not searched twice. Parts never searched are searched at once anyway. This run adds the Parts searched before, under a Tracker since gone.
**Revisit if:** another event should start a Schedule. Then add to `RunCause`, not a second trigger.

## What each run does

### One `new_releases` for every Tracker
**Chose:** each run polls every Tracker's Feed, and each Tracker's Rate limit bounds the requests.
**Over:** a Schedule per Tracker.
**Because:** Schedules are fixed and Trackers are Config. A slow Tracker says so in its own Rate limit.

### `missing_search` skips unless a Feed failed
**Chose:** an on-time run does nothing unless the last poll of a Feed that is on failed (`skipped: no Feed failed`, or `no Feed` with every Feed off). It asks no Tracker whose Feed is off. `schedule_run` and the first Tracker's run always search, and ask every Tracker. With no Tracker, none does (`no Tracker`). A run sets a mark in memory: a missing Part last searched before the run started is due, and the worker starts those at its own pace.
**Over:** queuing every missing Part at each run.
**Because:** with Feeds, timed searches only cost requests ([searching.md](searching.md#follow-feeds-search-on-add-and-in-the-backlog-search)). The mark is lost at a restart, and the next run sets it again.

### A Title's refresh follows its release date
**Chose:** how often `title_refresh` looks a Title up depends on what is still to come ([#2245]):

| The Title | Least time between lookups |
|---|---|
| every Part is out and, for a show, its status is ended | 150 days, by age only |
| a show with an episode airing within 7 days | none: every run |
| any other show with more to come | a week |
| a film not out yet | a day ([#2500]) |

An open Want does not make lookups more frequent.
**Over:** daily for every open Want's show and unreleased film, and weekly for an ended show; weekly for a show in mid-season too.
**Because:** what is out changes rarely, so it is looked up only as often as its age needs. Weekly in mid-season would list a new episode up to a week late, and the [lookup a Feed starts](searching.md#a-feed-release-for-an-unlisted-episode-looks-its-show-up-again) catches only an episode a Tracker posts. A film's digital date can appear any day.
**Revisit if:** shows whose status stays continuing for years after their last episode make up many of the weekly lookups.

### A refresh rests from the stored fill time
**Chose:** a `title_refresh` rest counts from this process's last lookup, else from the stored `metadata_at`, which a match and every successful lookup set ([#2260]).
**Over:** memory alone, where the first run after a restart looked up every such Title; a table of refresh times.
**Because:** `metadata_at` is already stored. A failed lookup does not set it, so after a restart that Title is tried again at the next run, at one call per failed Title.
**Revisit if:** failed lookups are so common that trying them all after a restart costs real calls.

## What a run records

### Run now answers as the run starts
**Chose:** `schedule_run` answers the run as started. Its end is read from `schedule_list`, or from its `schedule_ran` Event.
**Over:** answering once the run ends.
**Because:** a scan of a large Library takes minutes, longer than an MCP call waits ([#1524]). The cost: a caller who wants the result reads it again.

### Runs are kept apart in memory
**Chose:** `Schedules` holds the runs going on, by name, and refuses a second run of one. At start, before any run, every unfinished run in the store ends as `interrupted: Bowerbird stopped`.
**Over:** an OS lock file per Schedule; a lease row with a heartbeat.
**Because:** only `serve` opens the store ([#520]), so no other process can be running one.
**Revisit if:** a second process opens the store.

### An Event only for a run that did something
**Chose:** a run that failed or changed something logs `schedule_ran` with its `outcome`. One whose `Outcome` says `nothing` writes only its `schedule_run` row, and sends a `schedule` Nudge so an open page reads again. `pruning` logs `history_pruned` when it pruned, and nothing otherwise ([wants.md](wants.md)). A `new_releases` match starts a Job, which logs its own Events. `schedule_set` logs `schedule_changed`.
**Over:** an Event for every run.
**Because:** `new_releases` alone runs 96 times a day, which buried Activity in runs that changed nothing. The cost: only the last 10 runs of such a Schedule can be seen.
**Revisit if:** someone needs proof that such a Schedule ran on a given day.

### A stale Last run is marked on the page, not run again
**Chose:** the Schedules page does not show `missing_search`'s "no Tracker" once `tracker_list` lists one. It shows a Media path's scan newer than `library_scan`'s last run in that run's place ([#1910]).
**Over:** recording every Library scan as a `library_scan` run.
**Because:** a scan of one Media path is not the Schedule's run of all, and `media_path_list` already serves each scan. While `missing_search` is off, no new run would replace its "no Tracker".
**Revisit if:** another outcome goes stale before its next run. Then `schedule_list` should mark it.

[#520]: https://github.com/delicatematter/bowerbird/issues/520
[#1524]: https://github.com/delicatematter/bowerbird/issues/1524
[#1910]: https://github.com/delicatematter/bowerbird/issues/1910
[#2216]: https://github.com/delicatematter/bowerbird/issues/2216
[#2245]: https://github.com/delicatematter/bowerbird/issues/2245
[#2260]: https://github.com/delicatematter/bowerbird/issues/2260
[#2500]: https://github.com/delicatematter/bowerbird/issues/2500
[#2636]: https://github.com/delicatematter/bowerbird/issues/2636
[#2936]: https://github.com/delicatematter/bowerbird/issues/2936

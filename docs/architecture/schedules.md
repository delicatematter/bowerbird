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
| `search_again` | 1d | searches again for each Title flagged `search_again` whose Download is done and whose Media path is loaded |
| `stuck_downloads` | 1h | cancels each [stuck](downloads.md#a-stuck-download-is-canceled-by-a-schedule) Download |
| `library_scan` | 6h | finds files added or removed outside Bowerbird |
| `title_refresh` | 1d | looks Titles up again |
| `pruning` | 1d | deletes old Events and finished Jobs |
| `watch_sync` | 6h | reads what was watched; follows its feature |
| `certificate` | 1d | gets and renews the certificate; follows its feature |
| `prowlarr_sync` | 1h | makes the Trackers match Prowlarr's sites; follows its feature |

A loop looks at them at least once a minute and starts what is due.

## What is a Schedule

### Schedules are a fixed list; the Engine's pacing is not one
**Chose:** a Schedule is work a person would time, switch off or run now. The list is fixed (`SCHEDULE_DEFAULTS`), and nobody adds one. These stay inside the Engine:

- the worker round and the Media path probes
- matching of adopted Titles and pending Wants, with its backoff
- the spacing of searches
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

### `certificate`, `watch_sync` and `prowlarr_sync` follow their feature
**Chose:** each is on exactly while its feature is set up: Let's Encrypt for `certificate`, a Jellyfin or Plex with Sync watch data for `watch_sync`, a Prowlarr connection for `prowlarr_sync`. `ScheduleDefault::follows` names the feature, and the binary answers at every look whether it is on. `schedule_set` refuses the switch with a field error, while `when` stays editable. Turning the feature on runs the Schedule at once. Turning Sync watch data off runs `watch_sync` once more, to clear the plays it kept. Every save of the Prowlarr connection runs `prowlarr_sync`, and it stays on until no Tracker is Prowlarr's.
**Over:** a stored switch a person sets; a Schedule that is on with nothing to do.
**Because:** a switch that can disagree with its feature only misleads. Once a day is enough for a certificate, which renews a third of its lifetime before the end (BEHAVIORS.md 9.44). A failed request backs off by its own rule.

## When a run starts

### Every Span
**Chose:** `when` is a [Span](settings.md#a-length-of-time-is-a-span-no-key-names-its-unit) of at least `1m`. The next run is the last run's start plus that. There is no time of day, weekday or UTC offset.
**Over:** `daily` and `weekly` beside `every`; `{every: N, unit}`, which older builds stored and which still reads.
**Because:** every row then reads the same way. The cost: a daily job has no fixed hour.

- It slips by up to a second a run, about six minutes a year.
- A restart before it is due moves nothing. When it came due while Bowerbird was down, it runs at start or an hour later ([below](#no-overlap-one-catch-up-run-now-regardless)), and its hour moves to then.
- Run now, turning it on and retiming it all count the next run from then.

**Revisit if:** something needs a fixed hour of the day.

### No overlap, one catch-up, Run now regardless
**Chose:**

- A Schedule that runs is not started again. `schedule_run` answers Conflict, and an on-time run waits.
- A Schedule that could cancel, delete or pass over something only because a Tracker, the download client, a disk or Bowerbird was down starts no sooner than an hour after a launch (`ScheduleDefault::waits_at_launch`, `LAUNCH_WAIT`). That is `stuck_downloads` and `search_again`. The hour is fixed, whatever its `when`.
- Any other Schedule due while Bowerbird was down, or new, runs once at start.
- An off Schedule never runs by itself. `schedule_run` runs it and leaves it off.

**Over:** queuing a second run; running every missed slot; waiting at launch for every Schedule; waiting one `when`, where a scan put off 6 hours at each restart might never run.
**Because:** each run covers everything due, so a second one does the same work twice. A download client that started with Bowerbird has an hour to go on before a Download is judged stuck. The scan queued at the start has the hour to find a disk that is back; `search_again` run before it would pass over that disk's Titles for another day. The others cancel no Download and delete no media file at a launch:

- `library_scan` finds what was added or removed while Bowerbird was down. It changes nothing on a Media path that is not loaded ([library.md](library.md#the-unmounted-disk-guard-refuses-one-media-path-not-the-scan)), as a disk not mounted yet is.
- `watch_sync` keeps the plays it has when a Jellyfin or Plex does not answer.
- `prowlarr_sync` changes nothing unless Prowlarr gives its whole list.
- `title_refresh` keeps what is stored when a lookup fails.
- `pruning` goes by age, and keeps the Events a Sink has not read.

**Revisit if:** restarts come more often than every hour, so stuck Downloads are never canceled and flagged Titles never searched.

### A new Feed starts `new_releases` at once
**Chose:** each look compares the Trackers whose Feed is on with the last look. One more starts `new_releases` at once. The first look after a start counts every Feed as new.
**Over:** reading the one new Feed from the save itself; a run at every Tracker save.
**Because:** `new_releases` keeps one run at a time, so a run at once never overlaps a timed one, and one pass reads a Feed's cursor. An edit that adds no Feed costs the site nothing. A start costs one Feed read per Tracker.
**Revisit if:** restarts come so often that their Feed reads count against a site's limit.

## What each run does

### One `new_releases` for every Tracker
**Chose:** each run polls every Tracker's Feed, and each Tracker's Rate limit bounds the requests.
**Over:** a Schedule per Tracker.
**Because:** Schedules are fixed and Trackers are Config. A slow Tracker says so in its own Rate limit.

### No Schedule searches for what is missing
**Chose:** an older build's `missing_search` is gone. `ScheduleName::MissingSearch` stays so that its stored rows and Events read, and `schedule_list` leaves it out.
**Because:** only a Feed, a person, an agent, an added Tracker or a gap brings what is missing ([searching.md](searching.md#follow-feeds-search-on-add)).

### A Title's refresh follows its release date
**Chose:** how often `title_refresh` looks a Title up depends on what is still to come:

| The Title | Least time between lookups |
|---|---|
| every Part is out and, for a show, its status is ended | 150 days, by age only |
| a show with an episode airing within 7 days | none: every run |
| any other show with more to come | a week |
| a film not out yet | a day |
| one an older build stored without the facts Tag rules read | none: once, at the next run |

An open Want does not make lookups more frequent.
**Over:** daily for every open Want's show and unreleased film, and weekly for an ended show; weekly for a show in mid-season too.
**Because:** what is out changes rarely, so it is looked up only as often as its age needs. Weekly in mid-season would list a new episode up to a week late, and the [lookup a Feed starts](searching.md#a-feed-release-for-an-unlisted-episode-looks-its-show-up-again) catches only an episode a Tracker posts. A film's digital date can appear any day.
**Revisit if:** shows whose status stays continuing for years after their last episode make up many of the weekly lookups.

### A refresh rests from the stored fill time
**Chose:** a `title_refresh` rest counts from this process's last lookup, else from the stored `metadata_at`, which a match and every successful lookup set.
**Over:** memory alone, where the first run after a restart looked up every such Title; a table of refresh times.
**Because:** `metadata_at` is already stored. A failed lookup does not set it, so after a restart that Title is tried again at the next run, at one call per failed Title.
**Revisit if:** failed lookups are so common that trying them all after a restart costs real calls.

## What a run records

### Run now answers as the run starts
**Chose:** `schedule_run` answers the run as started. Its end is read from `schedule_list`, or from its `schedule_ran` Event.
**Over:** answering once the run ends.
**Because:** a scan of a large Library takes minutes, longer than an MCP call waits. The cost: a caller who wants the result reads it again.

### Runs are kept apart in memory
**Chose:** `Schedules` holds the runs going on, by name, and refuses a second run of one. At start, before any run, every unfinished run in the store ends as `interrupted: Bowerbird stopped`.
**Over:** an OS lock file per Schedule; a lease row with a heartbeat.
**Because:** only `serve` opens the store, so no other process can be running one.
**Revisit if:** a second process opens the store.

### An Event only for a run that did something
**Chose:** a run that failed or changed something logs `schedule_ran` with its `outcome`. One whose `Outcome` says `nothing` writes only its `schedule_run` row, and sends a `schedule` Nudge so an open page reads again. `pruning` logs `history_pruned` when it pruned, and nothing otherwise ([wants.md](wants.md)). A `new_releases` match starts a Job, which logs its own Events. `schedule_set` logs `schedule_changed`.
**Over:** an Event for every run.
**Because:** `new_releases` alone runs 96 times a day, which buried Activity in runs that changed nothing. The cost: only the last 10 runs of such a Schedule can be seen.
**Revisit if:** someone needs proof that such a Schedule ran on a given day.

### A stale Last run is marked on the page, not run again
**Chose:** the Schedules page shows a Media path's scan newer than `library_scan`'s last run in that run's place.
**Over:** recording every Library scan as a `library_scan` run.
**Because:** a scan of one Media path is not the Schedule's run of all, and `media_path_list` already serves each scan.
**Revisit if:** another outcome goes stale before its next run. Then `schedule_list` should mark it.

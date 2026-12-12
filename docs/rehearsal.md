# Rehearsal at full size

Bowerbird run natively against a generated catalogue of 500 films and 150 shows (about 6,000 episodes) and a matching library tree, with no real data and no real service. The cut-down guard in CI is `a_generated_library_scans_and_lists_within_its_bounds` in `crates/bowerbird/tests/stubs_flow.rs`.

## Budgets

| Budget | Held? | Measured |
|---|---|---|
| First scan under a minute | yes | 0.38 s |
| A page shows content within half a second | yes | 55 ms first load, 20 ms or less after |
| An operation an agent calls under a second | yes, but a first `takeover` | 9 ms or less; `takeover` 3.6 s for its first read, 0.26 s for the apply or another page after it |
| Memory under 300 MB | yes | 79 MB peak |

## Numbers

Seed 1, release build, an M-series Mac, 2026-12-12. Stub limits raised (`playground/rehearsal/settings.yaml`), so the times are Bowerbird's own, except the Takeover's: it runs at its default rate limit, as a person's would. Its rows come from a later run whose catalogue is a few items smaller.

The tree: 5,663 videos and many other files, 851 KB of content, 23 MB on disk (one block a file). Written in 0.6 s.

| Step | Wall time | Stub calls | Peak memory | Database |
|---|---|---|---|---|
| First scan (565 Titles adopted, 2 files not recognised) | 0.38 s | none | 65 MB | 8.9 MB |
| Metadata for every adopted Title | 127 s | TMDB 1,278 | 73 MB | 9.8 MB |
| Takeover plan (615 items) | 3.6 s | Radarr 2, Sonarr 130 | 73 MB | 9.8 MB |
| Takeover apply right after (389 Titles set, 147 Wants, 67 never upgrade) | 0.26 s | Radarr 2, Sonarr 2 | 73 MB | 9.8 MB |
| Feeds for 3 minutes, shadow mode | 180 s | Torznab 16, TMDB 3 | 79 MB | 9.8 MB |
| 30,000 Events (tags added and removed) | 4.6 s | none | 75 MB | 30.3 MB |

Metadata runs at most 600 calls a minute whatever `engine.adopted_calls_per_minute` says: its budget holds a burst of 10 and the worker asks once a second. At the default 100 a minute the same library takes about 13 minutes.

A Takeover's first read is one Sonarr call per monitored show, at Takeover's default 30 a second after a burst of 30; the apply reuses those reads and makes four calls ([takeover.md](architecture/takeover.md)). `takeover` reports its `calls`, `kept` and `elapsed_ms`.

Operations, after all of the above (30,000 Events, 164 Wants):

| Operation | Time | Answer |
|---|---|---|
| `title_list`, first page / last page / 500 | 1.8 / 3.6 / 4.7 ms | 48 / 49 / 242 KB |
| `want_list`, 100 / 500 | 2.1 / 4.3 ms | 59 / 101 KB |
| `job_list` 500 | 0.6 ms | 18 KB |
| `event_list`, 50 / 500 | 0.4 / 1.9 ms | 26 / 257 KB |
| `match_attempt_list` 500 | 0.7 ms | 0.1 KB |
| `warning_list`, `profile_list`, `root_list`, `feed_list` | 0.2 ms each | under 2 KB |
| `library_unmatched` with 3,301 not recognised, a page of 50 / 500 / the counts alone | 1.2 / 1.4 / 1.1 ms | 3 / 29 / 0.2 KB |
| `title_get`, the 20-season show (440 episodes) | 0.6 ms | 47 KB |
| `takeover` plan, a page of 100, within ten minutes of the last | 0.24 s | 28 KB; 62 KB over MCP |
| `library_scan`, first | 0.38 s | 1.3 MB before #290; now counts and the first 20 of each list, 5.3 KB in the CI guard whatever the size |
| `/metrics` | 8.9 ms | 22 KB |

Pages in headless Chrome, after 30,000 Events (`ui/scripts/pages.mjs`):

| Page | Shows content | Calls | Brought |
|---|---|---|---|
| Library, first load | 55 ms | 5 | |
| Wants | 15 ms | 3 | 30 KB |
| Profiles | 2 ms | 1 | 2 KB |
| Activity | 14 ms | 3 | 40 KB |
| On disk | 15 ms | 7 | 3 KB |
| Warnings | 2 ms | 1 | 0 KB |
| Config | 14 ms | 3 | 8 KB |
| Account | 2 ms | 1 | 0 KB |
| The 20-season show | 11 ms | 3 | 49 KB |
| A film | 14 ms | 3 | 3 KB |

The Library page left open through the first scan and all matching (150 s): 612 calls before this change, 362 after. `title_list` stayed at about one a second (118); the two On disk counts the nav and the page each read went from 486 calls to 240, as components on one key now share a read.

Slowest SQL: the open Wants with their Titles, 13 ms, at each Engine poll. Slowest hold of the one connection: a Takeover apply, 286 ms, with other calls waiting up to 198 ms behind it; the scan's commit, 211 ms.

## Running it again

Build both binaries in release and the UI (`pnpm build` in `ui/`). From the repository root:

```sh
target/release/bowerbird-stubs --generate-films 500 --generate-shows 150 library \
  --films /tmp/bowerbird-rehearsal/library/films --shows /tmp/bowerbird-rehearsal/library/shows
target/release/bowerbird-stubs --generate-films 500 --generate-shows 150 --feed-seconds 2 \
  --downloads /tmp/bowerbird-rehearsal/downloads &
STUB_API_KEY=any REHEARSAL_PASSWORD=rehearsal REHEARSAL_TOKEN=bbt_rehearsal-token \
  target/release/bowerbird --settings playground/rehearsal/settings.yaml \
  --set config.dir=$PWD/playground/rehearsal/config serve > /tmp/bowerbird-rehearsal/log &
node playground/rehearsal/rehearse.mjs --pid $! scan metadata takeover_plan takeover_apply \
  feeds:180 events:30000 operations
node ui/scripts/pages.mjs --email test@rehearsal.invalid --password rehearsal \
  --page /titles/<the longest show's id>
```

`--seed`, `--generate-seasons` and `--generate-episodes` change the catalogue; the tree command must be given the same. Each Stub counts its calls at `/debug/requests`. `pages.mjs --watch-seconds 150`, started before the scan, counts what an open Library page asks for while Titles are matched. Slow statements and store calls are in the log under `bowerbird_store::sql`. Delete `/tmp/bowerbird-rehearsal` to start over.

The `library_unmatched` row comes from the same tree plus 2,000 loose films (no year), 1,000 loose episodes (no show folder) and 500 empty folders, scanned once (0.55 s), timed over HTTP after.

The CI guard runs 100 films and 20 shows: a scan within 10 s and a page of `title_list` within 1 s, against 0.4 s and 5 ms here at five times the size. A busy runner stays far inside; a query per file or a list read whole does not.

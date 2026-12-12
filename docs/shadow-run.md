# Shadow run and cutover

For a person and their agent bringing Bowerbird up beside Sonarr, Radarr and Prowlarr on a real library. In shadow mode Bowerbird scans the library, matches it, follows the Indexers and decides what it would grab, but grabs nothing. Sonarr and Radarr keep running untouched. One Want at a time can go live to prove the whole path. When the decisions look right, the cutover below hands everything over.

Rehearse it first against the Stubs: the native run in [playground/README.md](../playground/README.md) with `--set engine.shadow=true`, a few films copied in as its "An existing library" section shows, and the Radarr and Sonarr Stubs for the Takeover.

Steps marked **Destructive** delete or replace files, or stop the old tools from fetching. Everything else can be undone by stopping Bowerbird.

## What a shadow run writes

With `engine.shadow: true` (the default, see [Shadow mode](architecture/vocabulary.md#cross-cutting)) and no live Want, Bowerbird writes only these.

| Where | What |
|---|---|
| `paths.data_dir` | `bowerbird.db` (with `-wal`, `-shm`), `cache/`, `backups/` (one per `backup` Schedule run, newest `backups.keep` kept), `config/` (only through `config_apply`). `workspaces/` stays empty. |
| Each Root | The [Probe](architecture/vocabulary.md#placement) writes, copies and deletes a small `.probe.bowerbird-*` file. A read-only Root is logged once at info (`a Root is read-only`) and probed again every ten minutes; nothing else is affected. A Root's folder is created only when it is missing, its parent exists and it never held a file. Scans never write. |
| Indexers (Prowlarr) | Searches and Feed polls, under each Indexer's rate limit. Torrent files are never fetched. |
| TMDB | Lookups, cached. |
| Radarr, Sonarr | Read only. `takeover` never writes to them. |
| qBittorrent | Nothing. |
| Jellyfin sink | Nothing: it is told only about placements. A Webhook sink receives every Event. |

Two things write anyway, shadow mode or not:

- A **live Want** grabs, downloads into qBittorrent's `bowerbird` category, unpacks into `workspaces/` and places into a Root, which must be writable. Each file is written as a hidden `.<name>.bowerbird-<job id>` beside its destination, then renamed; one a crash leaves is removed at the next start.
- `title_remove`, and answering a Warning `remove`, delete the Title's files only with `engine.delete_removed_files: true`. Leave it off (the default) for the whole run.

## Prepare

**Settings.** Start from [`shadow-run.settings.yaml`](shadow-run.settings.yaml). Secrets are references only (`{env: NAME}` or `{file: PATH}`). `bowerbird settings-schema` describes every key; `settings_effective` shows what loaded and from where. Settings are the deployment's file: changing one means a restart.

**Mounts.**

| Mount | Access | Why |
|---|---|---|
| `/data` (`paths.data_dir`) | read-write, Bowerbird's alone | State. Back it up with `backup_create`, not by copying a live database. |
| Existing library folders | **read-only** | Scans only read. A read-only mount proves nothing can be written there. |
| One empty folder, e.g. `/library/bowerbird` | read-write | The `default_root`, where a live Want's new film lands. Use the same filesystem as the downloads so placing can share blocks or hardlink. |
| qBittorrent's download folder | read-write, at the path `path_mappings` maps to | Only a live Want reads from it and, with `downloads.after_placing` set to remove, deletes from it. |

Keep the library folders apart from `/data` and from each other: Config refuses a Root that holds `/data` or lies in its `config/`, `cache/`, `backups/` or `workspaces/`, and two Roots where one is inside the other.

The published image (`ghcr.io/delicatematter/bowerbird:main`) runs as uid 65534: the library must be readable by it.

**qBittorrent.** Bowerbird adds and lists only its own category (`qbittorrent.category`, default `bowerbird`), so it never sees or touches Sonarr's or Radarr's torrents. `path_mappings` turns qBittorrent's paths into Bowerbird's when the two containers mount the downloads at different places.

**Indexers.** Keep Prowlarr. Each Indexer is a Torznab address behind it, `http://prowlarr:9696/<id>/`, with Prowlarr's API key. The key goes only into requests to Prowlarr: every stored or shown download link holds `⟦access:api_key⟧` in its place. Bowerbird follows each Feed; an Indexer whose empty query returns nothing useful takes `feed: false` and is searched about daily instead.

**Calling Bowerbird.** Every operation is reachable three ways, with a Token as `Authorization: Bearer bbt_…`:

| Surface | Address |
|---|---|
| MCP | `POST <url>/mcp`, streamable HTTP. A Host other than loopback or `auth.public_url`'s must be in `serve.mcp_allowed_hosts`. |
| REST | `POST <url>/api/v1/operations/<name>` with the input as a JSON body. |
| CLI | `BOWERBIRD_TOKEN=bbt_… bowerbird <name-with-dashes> --server <url> …`; on the host without `--server` it runs as the Local caller and needs no Token. |

Examples below are MCP tool calls: the operation and its arguments.

## Steps

| # | Do | Operation, example |
|---|---|---|
| 1 | Start `serve` with the settings above and an empty `/data`. | |
| 2 | Create the first user: open the UI, which shows the setup page (`/setup`) while there is none, or `POST /auth/setup` with `{"email", "password"}` (JSON). Once only. | |
| 3 | Make the agent a Token on the Account page, or on the host. Its value is shown once. | `bowerbird token-add --name shadow-agent --user <email>` |
| 4 | Define the Library: the existing folders as Roots and the empty one as `default_root`. Then the Indexers and the Jellyfin sink. Preview, then apply with the plan's `base`. Kinds are singular (`indexer`, not the folder name `indexers`). | `config_plan {"changes": [{"kind": "library", "id": "library", "item": {"roots": {"films": {"path": "/library/films"}, "shows": {"path": "/library/shows"}, "new": {"path": "/library/bowerbird"}}, "default_root": "new"}}, {"kind": "indexer", "id": "tracker-a", "item": {"url": "http://prowlarr:9696/1/", "api_key": {"env": "PROWLARR_API_KEY"}}}, {"kind": "jellyfin_sink", "id": "jellyfin", "item": {"url": "http://jellyfin:8096", "api_key": {"env": "JELLYFIN_API_KEY"}}}]}`, then `config_apply {"changes": [same], "base": "<plan.base>"}` |
| 5 | Check the Roots. A read-only Root shows `probe.found.read_only: true` and no `probe.error`: expected, nothing is placed there. | `root_list` |
| 6 | The `library_scan` Schedule scans at once, then every 6 hours. Read what it could not adopt; a folder that is not media is ignored for good. | `library_unmatched`, `library_ignore {"root_id": "films", "path": "Home Videos"}` |
| 7 | Watch details fill in, paced (`engine.adopted_calls_per_minute`). Done when `adopted_waiting` stops falling. | `match_attempt_list` |
| 8 | Answer what needs a pick: pass a candidate's `tmdb_id`. A `not_found` Title stays as it is, unmatched and never upgraded; give it the right id if you know one. | `title_refresh {"title_id": "title_…", "tmdb_id": 2316}` |
| 9 | Preview the takeover. It names every Radarr and Sonarr quality profile that has no Profile; map them all, or give a default. | `takeover {"plan": true, "profiles": {"HD-1080p": "1080p", "Ultra-HD": "4k-preferred"}, "default_profile": "any"}` |
| 10 | Apply it. Wants are searched at the worker's pace; a second run reports `unchanged`. | `takeover {"profiles": {…}, "default_profile": "any"}` |
| 11 | Take a first Backup. | `backup_create` |

What a Takeover does item by item is in [takeover.md](architecture/takeover.md). A Profile on a file whose name carries no quality (`Heat (1995).mkv`) upgrades nothing: Decide never replaces a file that meets no Level ([rules.md](architecture/rules.md)).

## Watching

| When | Look at | Good looks like |
|---|---|---|
| After an hour | `would_take_list {"since": "<when the run started>"}` | Everything it would have grabbed, Wants and upgrades of what is on disk alike, newest first: missing films and seasons have a Release you would have picked, and season packs win over singles. `by_level`, `by_indexer` and `bytes` sum the whole stretch. |
| | `title_get` for one film or show (its page in the UI) | `would_take` says what it would take for each Part, an upgrade too. |
| | `match_attempt_list`, Warnings page, `/metrics` `bowerbird_adopted_titles` | `needs_pick` answered, `unmatched` small and explained. |
| | `/metrics` `bowerbird_library_scan_files{outcome}` | `gone` 0; `adopted` plus `known` close to the files on disk. |
| After a day | `would_take_list {"since": "<yesterday>"}` | The day's totals: Levels you expect, no Indexer doing all the work, `bytes` your disk and connection would take. |
| | `feed_list`, `bowerbird_indexer_last_read_age_seconds`, `bowerbird_feed_poll_failing`, `bowerbird_indexer_failing` | Every Feed read within the hour, none failing. An Indexer that was down shows in `feed_list` `error` and `bowerbird_feed_poll_failing` only, with no Warning; Jobs started then fail "unavailable" and wait for the comb, about a day. |
| | `bowerbird_feed_releases_matched_total`, `bowerbird_jobs_finished_total{state="shadowed"}` | New Releases for wanted things become shadowed Jobs. Shadowed Jobs then level off: a Part whose shadowed choice meets its Profile is not combed again, so after the first days only new episodes and better Releases add any. Both counters restart with the process. |
| | `warning_list` | Only `file_gone` for files you really deleted. A `scan_refused` means a Root looked unmounted or lost too many files, and nothing in it changed: the On disk page says what to do. |
| After a week | Page through `would_take_list` and compare each choice with what Sonarr and Radarr grabbed for the same item (their History). | Same or better choices; anything worse is a Profile to change (`profile_check`, `release_explain`). |
| | `bowerbird_parts{state="needs_help"}`, `bowerbird_sink_behind_seconds`, `backup_list` | 0; under a minute; a Backup a day, the oldest let go past `backups.keep`. No `still_wanted` yet: it asks only once a Want and its Part have both waited `wants.ask_after_days` (180). |

Every metric: [metrics.md](metrics.md).

## Let one Want go live

Pick a film that is **not** on disk and that Radarr does not have (or unmonitor it there first, see below).

1. `want_add {"kind": "film", "name": "Toy Story", "year": 1995}`, or use a Want the Takeover made.
2. `want_live {"want_id": "want_…", "live": true}`. Its missing Parts are searched again at once.
3. Watch `job_list {"want_id": "want_…"}`: a Job with `shadow: false` goes through Fetch, Process, Place and Announce to `succeeded`. `qbittorrent_list` shows the Download.
4. The film is in the `default_root` as `Title (Year)/Title (Year) [Quality].ext`; Jellyfin was told about the folder (`sink_list` shows the send). The Want is fulfilled and gone; the Title's later upgrades are shadowed again.

## Stop the shadow run

Stop Bowerbird. Nothing in the library, Sonarr, Radarr or qBittorrent needs undoing. What is left: `/data`, the films live Wants placed in the `default_root`, and their torrents in qBittorrent's `bowerbird` category. Delete any of them by hand, or keep `/data` to resume later.

## Restore a Backup

[restore.md](restore.md). On the host: `bowerbird backup-check <backups.dir>/<name>` (the `name` from `backup_create` or `backup_list`). It is CLI only, as is the restore itself: stop, replace `bowerbird.db` and `config/`, start. Tokens are in the database and come back with it.

## Cutover beside Sonarr and Radarr

Only one tool may fetch a given film or episode. While Bowerbird is in shadow that is always the old tool. The handover is per item, then for everything at once.

### While Bowerbird is in shadow

Sonarr and Radarr keep monitoring, grabbing, importing and upgrading as before. Bowerbird sees their work at its next scan:

| They do | Bowerbird sees |
|---|---|
| Import a new file | Adopted; the Want for it is fulfilled. |
| Upgrade a file (old one deleted, new one beside it) | The old file gone and the new one adopted in the same scan: no Warning. |
| Delete a file | A `file_gone` Warning. Answer `want` (fetch it again) or `remove` (leave it out; files stay unless `delete_removed_files`). |

### Hand over one film or show

1. In Radarr or Sonarr: **unmonitor** it (the film, or the show and its seasons). They stop searching for it; their files stay.
2. Here: `want_live` on its Want (`want_add` first if the Takeover made none). For a Title already on disk with a Profile, upgrades stay shadowed until shadow mode goes off; only a Want goes live.
3. When Bowerbird places a file, Radarr or Sonarr see it only at their next rescan (Refresh, or their scheduled one), and record it as the item's file.

**Destructive:** a live Job that upgrades an existing file deletes the old one after placing the new one ([engine.md](architecture/engine.md#retire-the-old-file-after-the-commit)). If the other tool still monitors that item, it sees its file missing and searches again: unmonitor first.

### Before shadow mode goes off

| Must be true | Check |
|---|---|
| The Takeover was applied after the last change in Sonarr and Radarr. | `takeover {"plan": true, …}` reports everything `unchanged`. |
| Everything is unmonitored there, or Sonarr and Radarr are stopped. | Their Movies and Series pages; or their containers down. |
| The Adopted Profile is decided: what the library already holds gets this Profile at the next scan and is upgraded by it; unset, nothing adopted is upgraded. | `config_get {"kind": "library", "id": "library"}`, `adopted_profile` |
| The `default_root` is where new films and shows should go, and the Roots are mounted read-write. | `root_list`: no `probe.error`. |
| A Backup was taken. | `backup_create`, then `backup-check` |

### Turn shadow mode off

**Destructive, hard to undo.** Set `engine.shadow: false` and restart. Every Want and every Title with a Profile now grabs, places, and on upgrades deletes the file it replaces. This is the first point where Titles that have only a Profile (adopted, or handed over without a Want) start replacing files. What shadowed Jobs chose is cleared from the Titles at the start; `would_take_list` still lists the run. Prowlarr stays as Bowerbird's Indexer source.

### Undo the cutover

1. Set `engine.shadow: true` and restart. Jobs already running finish as they started.
2. In Sonarr and Radarr: monitor again, then Refresh / Rescan. They import what Bowerbird placed, as their own.
3. Files Bowerbird replaced on an upgrade are gone; Sonarr and Radarr search for them if their quality cutoff asks for more.

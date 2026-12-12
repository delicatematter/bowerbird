# Playground

Bowerbird against the Stubs: TMDB, Skyhook, Radarr's metadata service, a Torznab Indexer, qBittorrent, Jellyfin, Radarr and Sonarr stand-ins, no keys and no network. Add a Want and a few minutes later a tiny Matroska file (headers, no frames) sits in the Library.

```sh
BOWERBIRD_COMMIT=$(git rev-parse HEAD) docker compose up --build   # from playground/; builds both images from this checkout
open http://localhost:7979   # set up; type a name in the search bar (/) and want it
BOWERBIRD_TOKEN=bbt_playground-test-token bowerbird want-add --server http://localhost:7979 ...
docker compose down -v       # stop and forget everything
```

The first open lands on the setup page, and so does every start with the data wiped (`down -v`). No account exists until you create one there: use email `root@root.local` and password `root`, the playground's test account, which the check scripts below expect. Scripts send the Token `bbt_playground-test-token`, which `auth.seed` in `settings.yaml` gives from the compose file's environment; it belongs to nobody, so it works before setup too.

`docker compose pull` instead of `--build` runs the published `:main` images (amd64).

## First steps: import from Radarr and Sonarr

The Radarr Stub holds The Matrix and Fight Club with files, Toy Story and Up monitored with none, and Forrest Gump unmonitored. The Sonarr Stub monitors all of Breaking Bad (the first three episodes on disk), the first season of Game of Thrones (its first episode on disk), the episodes of Severance not aired yet, and none of Stranger Things (its first episode on disk). Their files are written into the `media` Root at start (`BOWERBIRD_STUBS_ARR_FILES`).

1. Settings > Library > Import (`/start?step=import`). Radarr `http://127.0.0.1:7983`, Sonarr `http://127.0.0.1:7984`, any API key.
2. Check: Radarr 5 films, 2 files, 2 wanted; Sonarr 4 shows, 5 files, 3 wanted. Nothing changes yet.
3. Import, under the Profile picked: the files are adopted where they lie, with their ids and tags; Toy Story, Up and the missing episodes become Wants; Stranger Things, unmonitored, is held with never upgrade; Forrest Gump, unmonitored with no file, is skipped. A second Import adds nothing.

An agent does the same with `import_check` and `import_run`, the addresses and keys in the input, and reads progress with `import_get`. The keys are kept nowhere.

| Port | Host port variable | Service | Setting it answers |
|---|---|---|---|
| 7979 | `BOWERBIRD_PORT` | Bowerbird: UI, REST at `/api/v1/operations/<name>`, MCP at `/mcp` | |
| 7980 | `TMDB_PORT` | TMDB Stub, and a drawn poster per film and show; Skyhook and Radarr's metadata service under `/skyhook/v1/tvdb` and `/radarr/v1` | `tmdb.url: http://127.0.0.1:7980/3`, `tmdb.image_url: http://127.0.0.1:7980/t/p/w342`, any `tmdb.api_key`; or with no key, `metadata: {films: radarr_metadata, shows: skyhook}`, `skyhook.url: http://127.0.0.1:7980/skyhook/v1/tvdb`, `radarr_metadata.url: http://127.0.0.1:7980/radarr/v1` |
| 7981 | `TORZNAB_PORT` | Torznab Indexer Stub | Indexer `url: http://127.0.0.1:7981/` |
| 7982 | `QBITTORRENT_PORT` | qBittorrent Stub | `qbittorrent.url: http://127.0.0.1:7982`, any or no login |
| 7983 | `RADARR_PORT` | Radarr Stub | the Import's Radarr: `http://127.0.0.1:7983`, any API key |
| 7984 | `SONARR_PORT` | Sonarr Stub | the Import's Sonarr: `http://127.0.0.1:7984`, any API key |
| 7985 | `JELLYFIN_PORT` | Jellyfin Stub | Jellyfin sink `url: http://127.0.0.1:7985`, any `api_key` |

A second Indexer, `public` (`config/indexers/public.yaml`), reads the Stubs' public site `/sites/public/` through the built-in script `public-json`. A film both Indexers find is two Releases, each with its own id, and a Job's story names the Indexer of each.

The variables move only the ports published on the host; inside, the containers keep theirs, so the settings stay as they are. A second playground beside the first needs its own ports and project name:

```sh
COMPOSE_PROJECT_NAME=bowerbird-playground-2 BOWERBIRD_PORT=17979 TMDB_PORT=17980 \
  TORZNAB_PORT=17981 QBITTORRENT_PORT=17982 RADARR_PORT=17983 SONARR_PORT=17984 \
  JELLYFIN_PORT=17985 docker compose up --build
```

A native run (below) also uses these ports; move the playground's ports with the variables above.

A download takes 60 to 600 seconds, one at a time. `DOWNLOAD_MIN_SECONDS=5 DOWNLOAD_MAX_SECONDS=20 docker compose up` makes it quicker. The catalogue is about 30 well-known films and 8 shows; two films are called Dune (1984 and 2021), so a search by title has to tell them apart, and two shows The Office (2001 and 2005), so a `The Office` show folder dropped into the Library waits on the On disk page for a pick; Attack on Titan is anime, its Releases numbered across seasons (`- 28`); Severance's third season is half aired, so its later episodes stay `unreleased`. Alien arrives as a stored RAR set to unpack; Arrival is encrypted, so each of its Releases is refused: after three in a row it needs help (`engine.max_failures`), its page lists the failures and how many are left untried, and Try next tries them. The best Release of Gladiator stalls, of Pulp Fiction loses its seeders a third of the way, of Inception errors, of Interstellar holds only a sample, and of Whiplash qBittorrent will not add: Bowerbird refuses each and places the next, and Activity says so. A film added by name alone gets the Profile `any`, so it takes the 2160p remux, the best on offer, and keeps it. A placed film stays in the stub client to seed; `downloads.after_placing: remove` in `settings.yaml` removes it once placed. The Library has two Roots: a stand-up special such as Bo Burnham: Inside goes to `library/standup` by the Placement script in `config/library/library.yaml`, everything else to `library/media`. Config is mounted read-only: edit the files in `config/` and restart.

## Watching it choose

Kestrel Point is made up and out today, whenever the playground starts. The first search for it starts its releases: a 1080p web at once, a 2160p web 2 minutes later, a PROPER of that at 4 minutes, and a remux at 15, each dated when it appears. Every other film is long out, so it chooses at once. The Profile `4k-in-minutes` (`config/profiles/`) chooses 6 minutes after the first better release is published, instead of an hour. Quicker downloads (`DOWNLOAD_MAX_SECONDS=60`) let the remux find the first file in place.

1. Search for Kestrel Point and add it with `4k-in-minutes`. Its page says **Choosing**: the releases it has seen, best first, each with its level and when it came out, and when it chooses, 6 minutes after the first better release.
2. A few minutes later the 2160p web and its PROPER join the list. At the stated time it chooses the PROPER, at level 2: it beat the plain 2160p web on being a PROPER. Activity has the Job's story: what it looked at, what it picked with its size and GB per hour, and why.
3. At 15 minutes the remux comes, a higher level (20 to 45 GB/h). It collects again from the remux's publish time and replaces the web file 6 minutes later.

The web level has no size range because the Stubs' files are tiny: Bowerbird measures a held file by its bytes, so under a range it would meet no level, and a file that meets no level is never replaced.

## An existing library

The Library is the `library` volume; `docker compose cp` puts files in it and a throwaway container takes them out (the Bowerbird image has no shell). Bowerbird scans every minute here (`schedules.defaults.library_scan` in `settings.yaml`; Settings > Schedules changes it live). Any file with a video extension will do, e.g. `touch "Heat (1995).mkv"`.

1. **A film dropped in by hand shows up.** `mkdir "Heat (1995)" && touch "Heat (1995)/Heat (1995).mkv" && docker compose cp "Heat (1995)" bowerbird:/tmp/bowerbird-playground/library/media/`. Within a minute Heat is in the Library, with no Want. A film the catalogue has, such as `The Godfather (1972)`, then gets its ids, poster and genre Tags on its own; Heat is not in it, so `match_attempt_list` says the metadata source found nothing. A file whose name gives no year is looked at inside: a Matroska title and `DATE_RELEASED` tag, or an `.nfo` beside it.
2. **A film deleted by hand is a Warning, not a download.** `docker run --rm -v bowerbird-playground_library:/library alpine rm -r "/library/media/Heat (1995)"`. A `file_gone` Warning appears; nothing is fetched. Answer `want` to want it again, or `remove`. Have a few films in the Library first: a scan that finds most of a Root gone refuses, as for an unmounted disk.
3. **A removed film is not taken in again.** Answer `remove`, then copy Heat back as in step 1: it stays out, listed by `library_unmatched` as `removed`.

`root_list` shows the filesystem under each Root and which placement methods worked there.

## Jellyfin

`config/jellyfin_sinks/jellyfin.yaml` points a Jellyfin sink at the Stub. A placed film makes one call naming its folder within `batch_seconds`, and so does a season pack. `curl localhost:7985/debug/calls` lists what the Stub was told; `sink_list` shows whether the sink is failing.

## The UI

Four pages in the header: Library, Wants, Activity and Settings. The Library is what is held: a film wanted with nothing on disk is on Wants only, and joins the Library when its first file is placed. Settings is a side list of subpages, each at `/settings/<page>`: Library, On disk, Profiles, Indexers, Downloads, Metadata, Sign-in and Tokens, Connections, Schedules, Warnings and Advanced; every setting and Config item shows on one of them. Open Warnings show as lines at the top of the Library; one opens at `/settings/warnings/<id>`, where it is answered, and × dismisses it. The Library narrows by name, Kind, Tag, Root and quality held; the filters sit in the address (`/?kind=film&tag=drama`), so a reload or Back keeps them. Wants narrows by name. The search bar (`/` from any page) shows what Bowerbird already knows as you type (its films and shows, held, wanted or neither, and earlier TMDB answers), then the TMDB Stub's half a second after the last key, each title once; one Bowerbird has shows its state and opens it. Any other opens the add dialog: the Profile you used last (else the default), for a show its kind and episodes; Enter adds, Escape cancels.

`node ui/scripts/flows.mjs --url http://localhost:7979 --password root --library <the media Root's folder> --shots <dir>` checks this in headless Chrome: four pages, every old address redirecting, a Warning raised on disk appearing in two browsers without a reload and dismissed from both by one, Arrival wanted with nothing on disk on Wants and not in the Library until a file of it is dropped in, every Settings subpage within three screens, the Library narrowed to films tagged drama and back (a reload and Back keep it, and a Tag taken off drops the Title live), the search bar showing what Bowerbird knows before the TMDB answer (which it holds back until then) and Dune (2021) once after, the add dialog preselecting the Profile last used, adding Dune (1984) with another, and a second dialog preselecting that one, Kestrel Point's Choosing table with one best, and signing out and in again: a reload keeps either state, and a refused Session returns to sign-in. Run it on a fresh playground, where it creates the test account itself, so the setup page is gone afterwards: it wants Arrival, Dune (2021), Dune (1984) and Kestrel Point and drops The Godfather and Bo Burnham: Inside into the Library folder.

## Every page fits a phone

`node ui/scripts/narrow.mjs --url http://localhost:7979 --password root` loads every page outside Settings at 390 px (the Library and its filters, Wants, each Want and Title page, a fulfilled Want's old address, Activity with every Job open, each Warning, the search panel and the add dialog) and fails when one is wider than the window, naming what sticks out, or when a Library card's poster does not load. `--widths 390,1440 --shots <dir>` saves each page at both widths. It needs a playground with something in it, so run it after `flows.mjs`; CI does not run it.

## Pages never wait on Loading

`node ui/scripts/stall.mjs --url http://localhost:7979 --password root --tabs 8` moves headless Chrome (a scratch profile) through every page twenty times in each of eight tabs. It fails when any call takes over a second or the browser holds other than one Live stream. `--hide-others --pause-ms 49000` puts all tabs but the first in the background and waits before moving, the case that stalled in #262. Like `flows.mjs`, it creates the test account on a fresh playground. It needs Chrome and a running playground, so CI does not run it.

## Without Docker

From the repository root, in two shells:

```sh
cargo run -p bowerbird-stubs -- --download-min-seconds 5 --download-max-seconds 20 \
  --arr-files /tmp/bowerbird-playground/library/media
TMDB_API_KEY=any JELLYFIN_API_KEY=any PLAYGROUND_TOKEN=bbt_playground-test-token \
  cargo run -p bowerbird -- --settings playground/settings.yaml \
  --set config.dir=$PWD/playground/config serve
```

A real tracker joins through a Config folder outside the repo: [`real-tracker.yaml.example`](real-tracker.yaml.example).

Each Stub flag also reads `BOWERBIRD_STUBS_<FLAG>`, e.g. `BOWERBIRD_STUBS_TMDB_PORT`; `--help` lists them. State lives under `/tmp/bowerbird-playground`; delete it to start over. The Stubs keep theirs in memory.

## At full size

`docs/rehearsal.md`: the Stubs serve a generated catalogue of any size (`--generate-films`, `--generate-shows`) and `bowerbird-stubs library` writes a matching tree of tiny files.

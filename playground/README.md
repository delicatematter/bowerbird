# Playground

Bowerbird against the Stubs: TMDB, a Torznab Indexer and qBittorrent stand-ins, no keys and no network. Add a Want and a few minutes later a placeholder file sits in the Library.

```sh
docker compose up --build    # from playground/; builds both images from this checkout
open http://localhost:7979   # add a Want, or: bowerbird want-add --server http://localhost:7979 ...
docker compose down -v       # stop and forget everything
```

`docker compose pull` instead of `--build` runs the published `:main` images (amd64).

| Port | Service | Setting it answers |
|---|---|---|
| 7979 | Bowerbird (UI, REST, MCP) | |
| 7980 | TMDB Stub | `tmdb.url: http://127.0.0.1:7980/3`, any `tmdb.api_key` |
| 7981 | Torznab Indexer Stub | Indexer `url: http://127.0.0.1:7981/` |
| 7982 | qBittorrent Stub | `qbittorrent.url: http://127.0.0.1:7982`, any or no login |

A download takes 60 to 600 seconds, one at a time. `DOWNLOAD_MIN_SECONDS=5 DOWNLOAD_MAX_SECONDS=20 docker compose up` makes it quicker. The catalogue is about 30 well-known films and 5 shows; Severance's third season is half aired, so its later episodes stay `unreleased`. Config is mounted read-only: edit the files in `config/` and restart.

## Without Docker

From the repository root, in two shells:

```sh
cargo run -p bowerbird-stubs -- --download-min-seconds 5 --download-max-seconds 20
TMDB_API_KEY=any cargo run -p bowerbird -- --settings playground/settings.yaml \
  --set config.dir=$PWD/playground/config serve
```

Each Stub flag also reads `BOWERBIRD_STUBS_<FLAG>`, e.g. `BOWERBIRD_STUBS_TMDB_PORT`; `--help` lists them. State lives under `/tmp/bowerbird-playground`; delete it to start over. The Stubs keep theirs in memory.

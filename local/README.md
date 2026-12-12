# local

Bowerbird from this checkout beside a real qBittorrent. qBittorrent is the image server runs: private trackers accept only client versions they know.

```sh
mkdir -p ~/.config/bowerbird-local/{config,data,secrets,qbittorrent} ~/Downloads/library/{downloads,movies,series,standup}
cp local/settings.example.yaml ~/.config/bowerbird-local/settings.yaml
BOWERBIRD_COMMIT=$(git rev-parse HEAD) docker compose -f local/compose.yaml up -d --build   # start
open http://127.0.0.1:7979   # first visit: create the account; Media paths /library/movies holds film, /library/series holds show, /library/standup holds standup
docker compose -f local/compose.yaml down   # stop
docker compose -f local/compose.yaml down && rm -rf ~/.config/bowerbird-local/{data,qbittorrent}   # wipe
```

| Variable | Default |
|---|---|
| `BOWERBIRD_LOCAL_SETTINGS`, `_CONFIG`, `_DATA`, `_SECRETS` (mounted at `/secrets`) | `~/.config/bowerbird-local/settings.yaml`, `config/`, `data/`, `secrets/` |
| `QBITTORRENT_LOCAL_CONFIG` | `~/.config/bowerbird-local/qbittorrent` |
| `LIBRARY`, at `/library` in both containers | `~/Downloads/library` |
| `BOWERBIRD_PORT`, `QBITTORRENT_PORT` (127.0.0.1 only) | `7979`, `8080` |

Each compose project (`-p`, default `bowerbird-local`) builds in its own cargo target cache, `<project>-target`, so worktrees building at once do not reuse each other's artifacts; cargo's home (registry, lock) is shared. The cost: a project's first build is cold (about 8 minutes alone, 10 with another beside it) and its cache takes about 1 GB. Remove a finished project's cache with `docker builder prune -f --filter 'description~="/<project>-target"'`.

qBittorrent needs no password from Bowerbird; from the host it wants the temporary one in `docker compose -f local/compose.yaml logs qbittorrent`.

## Indexers

Put each Secret in its own file in `~/.config/bowerbird-local/secrets/`, the value alone, mode 600; the container sees it under `/secrets/`. Then Settings > Indexers > Trackers: Add, the file's path in `access` (`/secrets/tracker_one.api_key`), Save. Or copy the tracker's example into `~/.config/bowerbird-local/config/indexers/`. An Indexer whose file is missing shows `ignored` and Bowerbird starts without it.

| Tracker | Secret files | Example |
|---|---|---|
| Tracker One | `tracker_one.api_key` | [`indexers/tracker_one.yaml.example`](indexers/tracker_one.yaml.example) |
| Tracker Two | `tracker_two.username`, `.password`; or `tracker_two.cookie` | [`indexers/tracker_two.yaml.example`](indexers/tracker_two.yaml.example) |
| Tracker Three | `tracker_three.username`, `.password` | [`indexers/tracker_three.yaml.example`](indexers/tracker_three.yaml.example) |

Prowlarr and Bowerbird behind one public address count together against a tracker's limits.
